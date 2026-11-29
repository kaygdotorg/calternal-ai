//! Worker subscriptions, permissions and retry behavior.
use super::*;

pub(super) fn observer(root: &Path) {
    std::fs::create_dir(root.join("kinds")).unwrap();
    std::fs::write(root.join("plugin.md"), "---\nplugin: observer\nname: Observer\nversion: 1.0.0\nformat: 1\nreads: calternal-chat.chats\ncalls: calternal-chat.chats.rename\n---\n").unwrap();
    std::fs::write(root.join("kinds/observations.md"), "---\nkind: observations\nname: Observation\nformat: 1\nfolder: Observations\neditable: operations\nfields:\n  title: text, required\n  weight: number\nstate:\n  seen: yes/no\noperations:\n  add: title\n  relay: code\n---\nRecords observations of committed changes.\n").unwrap();
    std::fs::write(root.join("operations.ts"), r#"
        import { on } from "@calternal/plugin-sdk";
        export const observe = on.change("collection:calternal-chat.chats", async (_item, s) => {
            const page = await s.query({ from: "calternal-chat.chats" });
            const item = await s.read(s.event.item!);
            const receipt = await s.write([{ add: { kind: "observer.observations", fields: {
                title: [s.me.id, s.space.id, item.records.length, page.rows.length].join("/"), weight: 0.25
            } } }], { effectKey: "observation" });
            const created = receipt.changes[0].id;
            await s.state.set(created, "seen", true, { effectKey: "seen" });
            if (await s.state.get(created, "seen") !== true) throw Error("state not visible");
        });
        export const relay = on.call("observations.relay", async ({ chat }: { chat: string }, s) =>
            s.call("calternal-chat.chats.rename", { item: chat, title: "Relay" }));
    "#).unwrap();
}

#[tokio::test]
async fn install_probe_registers_a_change_on_the_real_route() {
    let f = Fixture::new().await;
    f.install(checkout().join("plugins-v2/calternal-chat"))
        .await
        .unwrap();
    let chat = f.chat().await;
    let bundle = tempfile::tempdir().unwrap();
    observer(bundle.path());
    f.install(bundle.path().to_owned()).await.unwrap();
    f.call(
        f.owner.into(),
        "calternal-chat.chats.send",
        json!({"item":chat,"text":"Hello"}),
        Some("observed"),
    )
    .await
    .unwrap();
    let rows = f
        .call(
            f.owner.into(),
            "s.query",
            json!({"from":"observer.observations"}),
            None,
        )
        .await
        .unwrap();
    assert_eq!(rows["rows"].as_array().unwrap().len(), 1);
    let id = &rows["rows"][0]["id"];
    assert_eq!(rows["rows"][0]["fields"]["weight"], json!(0.25));
    assert_eq!(
        rows["rows"][0]["fields"]["title"],
        format!("{}/{}/1/1", f.owner, f.space)
    );
    let state = f
        .call(
            f.owner.into(),
            "s.state",
            json!({"op":"get","item":id,"key":"seen"}),
            None,
        )
        .await
        .unwrap();
    assert_eq!(state["value"], true);
    f.call(
        f.owner.into(),
        "observer.observations.relay",
        json!({"chat":chat}),
        Some("relay"),
    )
    .await
    .unwrap();
    let item = f
        .call(f.owner.into(), "s.read", json!({"item":chat}), None)
        .await
        .unwrap();
    assert_eq!(item["fields"]["title"], "Relay");
    let rows = f
        .call(
            f.owner.into(),
            "s.query",
            json!({"from":"observer.observations"}),
            None,
        )
        .await
        .unwrap();
    assert_eq!(
        rows["rows"].as_array().unwrap().len(),
        1,
        "a reaction cannot see its own call-chain changes"
    );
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
            } } }], { effectKey: "observation" });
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
async fn observation_limits_and_stale_writes_refuse_before_publication() {
    let f = Fixture::new().await;
    f.install(checkout().join("plugins-v2/calternal-chat"))
        .await
        .unwrap();
    let chat = f.chat().await;
    let bundle = tempfile::tempdir().unwrap();
    observer(bundle.path());
    f.install(bundle.path().into()).await.unwrap();
    let host = f.host.clone();
    let (owner, space) = (f.owner, f.space);
    tokio::task::spawn_blocking(move || {
        let write = |changes, key: String| {
            host.call(
                Actor::plugin(owner, "calternal-chat"),
                space,
                Call {
                    call: "s.write".into(),
                    input: json!({ "changes": changes }),
                    idempotency_key: Some(key),
                    slot_selection: None,
                },
            )
        };
        let oversized = json!([{"op":"add","kind":"calternal-chat.chats",
            "body":"x".repeat(9 * 1024 * 1024),"fields":{"title":"Oversized"}}]);
        assert_eq!(
            write(oversized, "oversized".into()).unwrap_err().code,
            ErrorCode::TooLarge
        );
        let overflow: Vec<_> = (0..129)
            .map(|i| {
                json!({"op":"add","kind":"calternal-chat.chats",
            "fields":{"title":format!("Overflow {i}")}})
            })
            .collect();
        assert_eq!(
            write(json!(overflow), "overflow".into()).unwrap_err().code,
            ErrorCode::TooLarge
        );
        for attempt in 0..33 {
            let stale = json!([{"op":"change","item":chat,"base":0,"fields":{"archived":true}}]);
            assert_eq!(
                write(stale, format!("stale-{attempt}")).unwrap_err().code,
                ErrorCode::Conflict
            );
        }
        let query = host
            .call(
                owner.into(),
                space,
                Call {
                    call: "s.query".into(),
                    input: json!({"from":"calternal-chat.chats"}),
                    idempotency_key: None,
                    slot_selection: None,
                },
            )
            .unwrap();
        assert_eq!(query["rows"].as_array().unwrap().len(), 1);
        let valid = json!([{"op":"change","item":chat,"base":1,"fields":{"archived":true}}]);
        write(valid, "valid".into()).unwrap();
    })
    .await
    .unwrap();
}
