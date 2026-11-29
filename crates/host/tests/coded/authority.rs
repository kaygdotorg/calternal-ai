//! Integration tests for coded worker isolation, ordering and admission.

use super::*;

#[tokio::test]
async fn foreign_kind_viewer_state_is_absent_from_reads_queries_and_matching() {
    let f = Fixture::new().await;
    f.install(checkout().join("plugins-v2/calternal-chat"))
        .await
        .unwrap();
    let bundle = tempfile::tempdir().unwrap();
    observer(bundle.path());
    f.install(bundle.path().to_owned()).await.unwrap();
    let item = f.chat().await;
    for (key, value) in [("pinned", json!(true)), ("draft", json!("Private draft"))] {
        f.call(
            f.owner.into(),
            "s.state",
            json!({"op":"set","item":item,"key":key,"value":value}),
            None,
        )
        .await
        .unwrap();
    }
    let owner = f
        .call(f.owner.into(), "s.read", json!({"item":item}), None)
        .await
        .unwrap();
    assert_eq!(owner["state"]["draft"], "Private draft");
    let plugin = Actor::plugin(f.owner, "observer");
    let read = f
        .call(plugin.clone(), "s.read", json!({"item":item}), None)
        .await
        .unwrap();
    assert_eq!(read["state"], json!({}));
    let query = f
        .call(
            plugin.clone(),
            "s.query",
            json!({"from":"calternal-chat.chats"}),
            None,
        )
        .await
        .unwrap();
    assert_eq!(query["rows"][0]["state"], json!({}));
    let pinned = f
        .call(
            plugin,
            "s.query",
            json!({"collection":"calternal-chat.pinned"}),
            None,
        )
        .await
        .unwrap();
    assert_eq!(pinned["rows"], json!([]));
}

#[tokio::test]
async fn revoked_installation_cannot_commit_the_next_worker_callback() {
    use calternal_auth::token::{hash, new_session_token};
    use calternal_types::InstallationId;

    let f = Fixture::new().await;
    f.install(checkout().join("plugins-v2/calternal-chat"))
        .await
        .unwrap();
    let bundle = tempfile::tempdir().unwrap();
    observer(bundle.path());
    let kind_path = bundle.path().join("kinds/observations.md");
    let kind = std::fs::read_to_string(&kind_path).unwrap();
    std::fs::write(
        &kind_path,
        kind.replace("  relay: code", "  pause: code\n  relay: code"),
    )
    .unwrap();
    use std::io::Write;
    std::fs::OpenOptions::new().append(true).open(bundle.path().join("operations.ts")).unwrap()
        .write_all(br#"
            export const pause = on.call("observations.pause", async (_, s) => {
                const add = title => s.write([{ add: { kind: "observer.observations", fields: { title } } }]);
                await add("before");
                await new Promise(resolve => setTimeout(resolve, 1000));
                await add("after");
            });
        "#).unwrap();
    f.install(bundle.path().to_owned()).await.unwrap();
    let installation = InstallationId::new();
    let credential = new_session_token().unwrap();
    // A disposable auth database supplies the normal session lookup path.
    let db_path = f._root.path().join("auth/system/auth.db");
    let account = f.owner.to_string();
    let digest = hash(&credential);
    tokio::task::spawn_blocking(move || {
        let now = calternal_types::now_ms();
        let db = rusqlite::Connection::open(db_path).unwrap();
        db.execute(
            "INSERT INTO installations(id,user_id,kind,name,token_hash,created_at,last_seen_at,expires_at)
             VALUES (?1,?2,'browser','Test browser',?3,?4,?4,?5)",
            rusqlite::params![installation.to_string(), account, digest, now, now + 60_000],
        ).unwrap();
    }).await.unwrap();
    let (host, space) = (f.host.clone(), f.space);
    let pending = tokio::spawn(async move {
        host.session_call(
            &credential,
            space,
            Call {
                call: "observer.observations.pause".into(),
                input: json!({}),
                idempotency_key: None,
                slot_selection: None,
            },
        )
        .await
    });
    let observation = || {
        f.call(
            f.owner.into(),
            "s.query",
            json!({"from":"observer.observations"}),
            None,
        )
    };
    tokio::time::timeout(std::time::Duration::from_secs(6), async {
        loop {
            if observation().await.unwrap()["rows"][0]["fields"]["title"] == "before" {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    f.auth.revoke(f.owner, installation).await.unwrap();
    assert_eq!(
        pending.await.unwrap().unwrap_err().code,
        ErrorCode::Unauthorized
    );
    let rows = observation().await.unwrap();
    assert_eq!(rows["rows"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn ad_hoc_query_rejects_excess_sort_columns() {
    let f = Fixture::new().await;
    f.install(checkout().join("plugins-v2/calternal-chat"))
        .await
        .unwrap();
    let call = f
        .call(
            f.owner.into(),
            "s.query",
            json!({
                "from": "calternal-chat.chats",
                "sort": vec!["edited desc"; 9],
            }),
            None,
        )
        .await;
    assert_eq!(call.unwrap_err().code, ErrorCode::InvalidInput);
}

#[tokio::test]
async fn replay_retries_a_busy_observation_once() {
    let f = Fixture::new().await;
    f.install(checkout().join("plugins-v2/calternal-chat"))
        .await
        .unwrap();
    let item = f.chat().await;
    let bundle = tempfile::tempdir().unwrap();
    observer(bundle.path());
    std::fs::write(
        bundle.path().join("operations.ts"),
        r#"
        import { on } from "@calternal/plugin-sdk";
        export const observe = on.change("collection:calternal-chat.chats", async (_, s) => {
            const item = await s.read(s.event.item);
            const receipt = await s.write([{ add: { kind: "observer.observations", fields: {
                title: String(item.records.length)
            } } }]);
            if (item.records.length === 1) {
                while (await s.state.get(receipt.changes[0].id, "seen") !== true) {
                    await new Promise(resolve => setTimeout(resolve, 100));
                }
            }
        });
        export const relay = on.call("observations.relay", async () => null);
    "#,
    )
    .unwrap();
    f.install(bundle.path().to_owned()).await.unwrap();

    let append = |body: &str| Call {
        call: "s.write".into(),
        input: json!({"changes":[{"op":"append record","item":item,"record":{"body":body}}]}),
        idempotency_key: Some(body.to_owned()),
        slot_selection: None,
    };
    let writer = Actor::plugin(f.owner, "calternal-chat");
    let first = f
        .host
        .clone()
        .trusted_call(writer.clone(), f.space, append("First"));
    let first = tokio::spawn(first);
    let observations = || {
        f.call(
            f.owner.into(),
            "s.query",
            json!({"from":"observer.observations"}),
            None,
        )
    };
    tokio::time::timeout(std::time::Duration::from_secs(6), async {
        loop {
            if observations().await.unwrap()["rows"][0]["fields"]["title"] == "1" {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();

    let retry = || {
        f.host
            .clone()
            .trusted_call(writer.clone(), f.space, append("Second"))
    };
    let written = retry().await.unwrap();
    let marker = observations().await.unwrap()["rows"][0]["id"].clone();
    f.call(
        f.owner.into(),
        "s.state",
        json!({
            "op":"set", "item":marker, "key":"seen", "value":true,
        }),
        None,
    )
    .await
    .unwrap();
    first.await.unwrap().unwrap();
    assert_eq!(
        observations().await.unwrap()["rows"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    for _ in 0..2 {
        assert_eq!(retry().await.unwrap(), written);
        assert_eq!(
            observations().await.unwrap()["rows"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
    }
}

#[tokio::test]
async fn coded_route_rejects_two_part_alias() {
    let f = Fixture::new().await;
    f.install(checkout().join("plugins-v2/calternal-chat"))
        .await
        .unwrap();
    let item = f.chat().await;
    let alias = f
        .call(
            f.owner.into(),
            "calternal-chat.rename",
            json!({
                "item":item, "title":"Alias",
            }),
            None,
        )
        .await;
    assert_eq!(alias.unwrap_err().code, ErrorCode::Forbidden);
}

#[tokio::test]
async fn coded_worker_process_admission_is_shared_within_one_space() {
    let f = Fixture::new().await;
    let second = f.auth.create("Another owner").await.unwrap().id;
    let auth = f.auth.clone();
    let second_space = tokio::task::spawn_blocking(move || {
        auth.spaces()
            .list(second)
            .unwrap()
            .into_iter()
            .find(|space| space.personal)
            .unwrap()
            .id
    })
    .await
    .unwrap();
    let roots = tempfile::tempdir().unwrap();
    let mut endpoints = Vec::new();
    for index in 0..5 {
        let id = format!("worker-{index}");
        let path = roots.path().join(&id);
        std::fs::create_dir_all(path.join("kinds")).unwrap();
        std::fs::write(
            path.join("plugin.md"),
            format!("---\nplugin: {id}\nname: Worker {index}\nversion: 1.0.0\nformat: 1\n---\n"),
        )
        .unwrap();
        std::fs::write(path.join("kinds/jobs.md"),
            "---\nkind: jobs\nname: Jobs\nformat: 1\nhidden: keep 7d\nfields:\n  title: text, required\noperations:\n  ping: code\n---\nTest worker admission.\n"
        ).unwrap();
        std::fs::write(path.join("operations.ts"),
            "import { on } from '@calternal/plugin-sdk'; export const ping = on.call('jobs.ping', () => 'ready');"
        ).unwrap();
        f.install(path.clone()).await.unwrap();
        endpoints.push((id, path));
    }
    for (id, _) in &endpoints[..4] {
        let result = f
            .call(f.owner.into(), &format!("{id}.jobs.ping"), json!({}), None)
            .await
            .unwrap();
        assert_eq!(result, "ready");
    }
    let (extra, path) = endpoints.last().unwrap();
    let endpoint = format!("{extra}.jobs.ping");
    let overflow = f.call(f.owner.into(), &endpoint, json!({}), None).await;
    assert_eq!(overflow.unwrap_err().code, ErrorCode::RetryAfter);

    let host = f.host.clone();
    let path = path.clone();
    tokio::task::spawn_blocking(move || host.install_local(second, second_space, &path, true))
        .await
        .unwrap()
        .unwrap();
    let result = f
        .host
        .clone()
        .trusted_call(
            second.into(),
            second_space,
            Call {
                call: endpoint,
                input: json!({}),
                idempotency_key: None,
                slot_selection: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(result, "ready");
}
