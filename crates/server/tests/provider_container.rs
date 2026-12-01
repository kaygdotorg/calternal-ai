//! Account-free provider proof in the shipped container layout, when its fixture image exists.
mod machines_common;
#[path = "../../../tests/support/podman_guard.rs"]
mod podman_guard;
use machines_common::*;
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    process::{Command, Stdio},
    time::Duration,
};
use uuid::Uuid;

// Allow up to three standard 20-second polls for real Podman work. Normal
// turn release must finish before the 90-second local lease expiry.
const ENGINE_TEST_LIMIT: Duration = Duration::from_secs(60);

#[tokio::test(flavor = "multi_thread")]
async fn fake_provider_streams_through_podman_and_the_mounted_operation_cli() {
    let Ok(image) = std::env::var("CALTERNAL_TEST_LEGACY_PROVIDER_IMAGE") else {
        eprintln!(
            "SKIPPED: set CALTERNAL_TEST_LEGACY_PROVIDER_IMAGE to the account-free fixture image"
        );
        return;
    };
    let data = TempDir::new("provider-container-data");
    let mut server = Server::start_with_standard_timing(
        &data.0,
        free_port(),
        &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../plugins"),
    );
    let mdir = TempDir::new("provider-container-machine");
    let code = server.code(&server.owner).await;
    assert_eq!(enrol(&server.url(), &code, &mdir.0), 0);
    let _containers = podman_guard::PodmanGuard::new(mdir.0.join("sandboxes"));
    let _machine = Proc(
        Command::new(BIN)
            .args([
                "machine",
                "run",
                "--backend",
                "podman",
                "--image",
                &image,
                "--dir",
            ])
            .arg(&mdir.0)
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap(),
    );
    wait_online(&server, &server.owner, 1).await;
    let space = server.owned_space(&server.owner).await;
    let account = Uuid::parse_str(&server.principal(&server.owner).await.0).unwrap();
    let call = |operation: &'static str, input: Value| {
        let server = &server;
        async move {
            let (status, reply) = server
                .call(
                    &server.owner,
                    "/api/v1/operations",
                    Some(json!({
                        "request_id":Uuid::new_v4(),"operation":operation,"input":input,
                    })),
                )
                .await;
            assert_eq!(status, 200, "{operation}: {status}");
            reply["data"].clone()
        }
    };
    let sign_in = call(
        "provider.sign_in.start",
        json!({
            "space_id":space,"provider_id":"calternal-claude-code"
        }),
    )
    .await;
    let sign_in_id = sign_in["id"].clone();
    tokio::time::timeout(ENGINE_TEST_LIMIT, async {
        loop {
            let requests = call("requests.list", json!({})).await;
            if requests["requests"]
                .as_array()
                .unwrap()
                .iter()
                .any(|request| {
                    request["id"] == sign_in_id
                        && request["detail"]["url"]
                            == "https://claude.ai/oauth/authorize?state=FIXTURE_BROWSER_LINK"
                })
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("private provider prompt did not arrive");
    call(
        "provider.sign_in.answer",
        json!({
            "id":sign_in_id,"code":"FIXTURE_BROWSER_ANSWER"
        }),
    )
    .await;
    tokio::time::timeout(ENGINE_TEST_LIMIT, async {
        loop {
            let result = call("provider.sign_in.status", json!({"id":sign_in_id})).await;
            if result["status"] == "done" {
                break;
            }
            assert_eq!(result["status"], "pending");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("provider sign-in did not complete");
    let account_home = mdir.join(&format!("sandboxes/accounts/{account}"));
    assert_eq!(
        std::fs::read_to_string(account_home.join("provider-login/.credentials.json")).unwrap(),
        "FIXTURE_MACHINE_ONLY_LOGIN"
    );

    let thread = Uuid::new_v4();
    let mut command = tokio::process::Command::new(BIN);
    command.kill_on_drop(true);
    command
        .args([
            "--json",
            "agent",
            "--base-url",
            &server.url(),
            "--token-file",
        ])
        .arg(data.join("appdata/dev-tokens/owner.token"))
        .args([
            "run",
            "--space-id",
            &space,
            "--thread-id",
            &thread.to_string(),
            "--prompt",
            "hello",
        ]);
    let out = tokio::time::timeout(ENGINE_TEST_LIMIT, command.output())
        .await
        .unwrap()
        .unwrap();
    assert!(
        out.status.success(),
        "{} / {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(!stdout.contains("PRIVATE_LOGIN_SENTINEL"));
    let frames: Vec<Value> = stdout
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    assert!(frames.iter().any(|v| v["event"]["type"] == "text_delta"));
    assert!(frames.iter().any(|v| v["event"]["type"] == "tool_finished"));
    let job = &frames.last().unwrap()["job"];
    assert_eq!(job["state"], "done");
    wait_container_removed(account, thread, ENGINE_TEST_LIMIT).await;
    let root = mdir.join(&format!("sandboxes/accounts/{account}"));
    assert!(root.join("threads").join(thread.to_string()).exists());
    let id = job["id"].as_str().unwrap();
    let deadline = std::time::Instant::now() + ENGINE_TEST_LIMIT;
    loop {
        let (status,v)=server.call(&server.owner,"/api/v1/operations",Some(json!({"request_id":Uuid::new_v4(),"operation":"agent.discard","input":{"job_id":id}}))).await;
        assert_eq!(status, 200, "{v}");
        if v["data"]["discard"] == "done" {
            break;
        }
        assert_eq!(v["data"]["discard"], "pending", "{v}");
        assert!(std::time::Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(!root.join("threads").join(thread.to_string()).exists());
    assert!(root.join("spaces").join(&space).join("home").exists());

    let live_thread = Uuid::new_v4();
    let run = server.request_run(&server.owner, &space, live_thread).await;
    let lease = run["lease_id"].as_str().unwrap();
    // The exec itself waits for sandbox startup and proves the lease was usable.
    // Waiting for a separate capacity report ties this test to the poll phase.
    let exec = server
        .exec(
            &server.owner,
            lease,
            &["sh", "-c", "echo retained > marker"],
        )
        .await;
    let (_, _, exit) = server.output(&server.owner, &exec, ENGINE_TEST_LIMIT).await;
    assert_eq!(exit["code"], 0, "{exit}");
    server.proc.signal("-TERM");
    assert_eq!(server.proc.wait_exit(Duration::from_secs(25)), Some(0));
    // The remote machine can lose its poll during server shutdown. Its local
    // lease then expires, and the next reconnect retry removes the sandbox.
    let lease_ttl = calternal_server::machines::Settings::default().lease_ttl;
    wait_container_removed(account, live_thread, lease_ttl + Duration::from_secs(45)).await;
    assert_eq!(
        std::fs::read_to_string(
            root.join("threads")
                .join(live_thread.to_string())
                .join("work/marker")
        )
        .unwrap(),
        "retained\n"
    );
}
