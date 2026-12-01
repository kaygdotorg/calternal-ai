//! Exercise one-time refresh tokens through the real mounted Claude Code wrapper.

use super::*;

struct TokenEndpoint(Arc<std::sync::atomic::AtomicU32>);

impl TokenEndpoint {
    async fn start() -> (Self, SocketAddr, tokio::task::JoinHandle<()>) {
        use std::sync::atomic::{AtomicU32, Ordering};
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let generation = Arc::new(AtomicU32::new(0));
        let current = generation.clone();
        let server = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                use tokio::io::{AsyncBufReadExt, BufReader};
                let mut stream = BufReader::new(stream);
                let mut request = String::new();
                if stream.read_line(&mut request).await.unwrap() == 0 {
                    continue;
                }
                let old = request.trim().parse::<u32>().unwrap();
                let result =
                    current.compare_exchange(old, old + 1, Ordering::SeqCst, Ordering::SeqCst);
                let response = result
                    .map(|_| (old + 1).to_string())
                    .unwrap_or_else(|_| "expired".into());
                stream
                    .write_all(format!("{response}\n").as_bytes())
                    .await
                    .unwrap();
            }
        });
        (Self(generation), address, server)
    }

    fn generation(&self) -> u32 {
        self.0.load(std::sync::atomic::Ordering::SeqCst)
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn persists_one_time_refresh_across_sequential_and_overlapping_runs() {
    let _serial = CONTAINER_TEST.lock().await;
    let root = tempfile::tempdir().unwrap();
    if backend(root.path()).await.is_none() {
        return;
    }
    let _containers = PodmanGuard::new(root.path());
    let profile = tempfile::tempdir().unwrap();
    let credential = profile.path().join(".credentials.json");
    calternal_fsio::write_atomic_mode(&credential, br#"{"refresh":0}"#, 0o600).unwrap();
    let other = profile.path().join("unrelated");
    std::fs::write(&other, "keep").unwrap();

    let (template, actor) = request();
    let request = || StartRun {
        program: template.program.clone(),
        space: template.space,
        scope: template.scope,
        targets: vec![Uuid::now_v7()],
        actor: actor.clone(),
    };
    let (endpoint, address, server) = TokenEndpoint::start().await;
    let backend = PodmanBackend::new("podman", root.path(), image())
        .with_run_sign_in(
            actor.account,
            template.space,
            "calternal-chat-claude-code.calternal-provider-claude-code".into(),
            credential.clone(),
            ".claude/.credentials.json",
        )
        .unwrap();
    let service = Arc::new(make_service(Arc::new(backend), address));

    for expected in 1..=2 {
        let mut run = service.start(request()).await.unwrap();
        refresh_run(&service, &actor, &mut run, expected).await;
        service.stop(run.id, &actor).await.unwrap();
        assert!(run.wait_exit().await.error.is_none());
        assert_eq!(stored_generation(&credential), expected);
    }

    let mut first = service.start(request()).await.unwrap();
    let next = request();
    let launcher = service.clone();
    let mut second = tokio::spawn(async move { launcher.start(next).await.unwrap() });
    let overlap = timeout(Duration::from_millis(500), &mut second).await;
    refresh_run(&service, &actor, &mut first, 3).await;
    service.stop(first.id, &actor).await.unwrap();
    assert!(first.wait_exit().await.error.is_none());
    let mut second = match overlap {
        Err(_) => timeout(Duration::from_secs(15), second)
            .await
            .unwrap()
            .unwrap(),
        Ok(run) => {
            let run = run.unwrap();
            service.stop(run.id, &actor).await.unwrap();
            let _ = run.wait_exit().await;
            panic!("a second run seeded before the first released its sign-in");
        }
    };
    refresh_run(&service, &actor, &mut second, 4).await;
    service.stop(second.id, &actor).await.unwrap();
    assert!(second.wait_exit().await.error.is_none());
    assert_eq!(stored_generation(&credential), 4);

    let failed = service.start(request()).await.unwrap();
    send_start(&service, failed.id, &actor).await;
    send(
        &service,
        failed.id,
        &actor,
        2,
        send_prompt("rotate-then-fail"),
    )
    .await;
    let status = timeout(Duration::from_secs(15), failed.wait_exit())
        .await
        .unwrap();
    assert!(status.code.is_some_and(|code| code != 0));
    assert!(status.error.is_none());
    assert_eq!(stored_generation(&credential), 5);

    let unchanged = service.start(request()).await.unwrap();
    let before = credential.metadata().unwrap();
    service.stop(unchanged.id, &actor).await.unwrap();
    assert!(unchanged.wait_exit().await.error.is_none());
    use std::os::unix::fs::MetadataExt;
    assert_eq!(credential.metadata().unwrap().ino(), before.ino());
    assert_eq!(before.mode() & 0o777, 0o600);

    let mut closing = service.start(request()).await.unwrap();
    refresh_run(&service, &actor, &mut closing, 6).await;
    service.drain().await.unwrap();
    assert!(closing.wait_exit().await.error.is_none());
    assert_eq!(endpoint.generation(), 6);
    assert_eq!(stored_generation(&credential), 6);
    assert_eq!(std::fs::read_to_string(other).unwrap(), "keep");
    server.abort();
}

async fn refresh_run(
    service: &RunService,
    actor: &Actor,
    run: &mut calternal_machine::run_service::RunHandle,
    generation: u32,
) {
    send_start(service, run.id, actor).await;
    send(service, run.id, actor, 2, send_prompt("rotate-test-login")).await;
    assert_eq!(
        collect_reply(&mut run.events, &mut Vec::new(), &mut 0).await,
        format!("Refreshed {generation}")
    );
}

fn stored_generation(credential: &Path) -> u32 {
    let read: Value = serde_json::from_slice(&std::fs::read(credential).unwrap()).unwrap();
    read["refresh"].as_u64().unwrap() as u32
}
