//! Exercise the real storage route and Chat bundle in the OS sandbox.
#![cfg(target_os = "linux")]

use calternal_auth::{Auth, AuthConfig};
use calternal_host::{Call, Host, WorkerRuntime};
use calternal_types::{AccountId, Actor, ErrorCode, SpaceId};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;

struct Fixture {
    _root: tempfile::TempDir,
    host: Arc<Host>,
    auth: Auth,
    owner: AccountId,
    space: SpaceId,
}

fn checkout() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn program(override_var: &str, executable: &str) -> PathBuf {
    let candidate = if let Some(path) = std::env::var_os(override_var) {
        PathBuf::from(path)
    } else {
        let path = std::env::var_os("PATH").expect("the dev shell supplies a PATH");
        std::env::split_paths(&path)
            .map(|directory| directory.join(executable))
            .find(|candidate| candidate.is_file())
            .unwrap_or_else(|| panic!("{executable} is missing from PATH; run in nix develop"))
    };
    candidate.canonicalize().unwrap()
}

impl Fixture {
    async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let auth_dir = root.path().join("auth");
        let auth = tokio::task::spawn_blocking(move || {
            Auth::open(&auth_dir, AuthConfig::new("http://localhost").unwrap())
        })
        .await
        .unwrap()
        .unwrap();
        let owner = auth.create("Ada").await.unwrap().id;
        let directory = auth.spaces();
        let space = tokio::task::spawn_blocking(move || directory.list(owner))
            .await
            .unwrap()
            .unwrap()
            .into_iter()
            .find(|s| s.personal)
            .unwrap()
            .id;
        let runtime = WorkerRuntime::new(
            program("CALTERNAL_TEST_BWRAP", "bwrap"),
            program("CALTERNAL_TEST_NODE", "node"),
            checkout().join("packages/plugin-sdk"),
        )
        .unwrap();
        let host = Arc::new(
            Host::new(root.path().into(), auth.clone(), 7)
                .unwrap()
                .with_worker_runtime(runtime),
        );
        Self {
            _root: root,
            host,
            auth,
            owner,
            space,
        }
    }

    async fn install(&self, path: PathBuf) -> calternal_types::Result<()> {
        let (host, owner, space) = (self.host.clone(), self.owner, self.space);
        tokio::task::spawn_blocking(move || host.install_local(owner, space, &path, true))
            .await
            .unwrap()
    }

    async fn call(
        &self,
        actor: Actor,
        call: &str,
        input: Value,
        key: Option<&str>,
    ) -> calternal_types::Result<Value> {
        self.host
            .clone()
            .trusted_call(
                actor,
                self.space,
                Call {
                    call: call.into(),
                    input,
                    idempotency_key: key.map(str::to_owned),
                    slot_selection: None,
                },
            )
            .await
    }

    async fn chat(&self) -> Value {
        self.call(self.owner.into(), "s.write", json!({"changes":[{"op":"add","kind":"calternal-chat.chats","fields":{"title":"A small chat"}}]}), None)
            .await.unwrap()["changes"][0]["id"].clone()
    }
}

#[tokio::test]
async fn chat_composer_verifies_legacy_anchor_and_projects_canonical_quote() {
    let f = Fixture::new().await;
    f.install(checkout().join("plugins-v2/calternal-chat"))
        .await
        .unwrap();
    let item = f.chat().await;
    let route = "calternal-chat.chats.send";
    let person = Actor::account(f.owner);
    let first = f
        .call(
            person.clone(),
            route,
            json!({"item":item,"text":"Original"}),
            None,
        )
        .await
        .unwrap();
    let anchor = &first["changes"][0]["anchor"];
    let link = &first["changes"][0]["link"];
    let input = json!({"item":item,"text":"Reply","quote":anchor});
    let sent = f
        .call(person.clone(), route, input.clone(), Some("quote"))
        .await
        .unwrap();
    assert_eq!(
        f.call(person.clone(), route, input, Some("quote"))
            .await
            .unwrap(),
        sent
    );
    let view = f
        .call(person.clone(), "s.read", json!({"item":item}), None)
        .await
        .unwrap();
    let reply = &view["records"][1];
    assert_eq!(reply["fields"]["quote"], *anchor);
    assert_eq!(reply["values"]["quote"], *link);
    assert_eq!(reply["quotePreviews"]["section-1"]["link"], *link);
    assert_eq!(reply["quotePreviews"]["section-1"]["excerpt"], "Original");

    let other = f
        .call(
            person.clone(),
            "s.write",
            json!({"changes":[{
                "op":"add","kind":"calternal-chat.chats","fields":{"title":"Another chat"}
            }]}),
            None,
        )
        .await
        .unwrap();
    let error = f
        .call(
            person,
            route,
            json!({"item":other["changes"][0]["id"],"text":"Reply","quote":anchor}),
            None,
        )
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound);
}

#[tokio::test]
async fn real_chat_send_rename_and_replay() {
    let f = Fixture::new().await;
    f.install(checkout().join("plugins-v2/calternal-chat"))
        .await
        .unwrap();
    let item = f.chat().await;
    let owner = Actor::account(f.owner);
    f.call(
        owner.clone(),
        "calternal-chat.chats.send",
        json!({"item":item,"text":"Prime the append cache"}),
        Some("prime"),
    )
    .await
    .unwrap();
    let wrong_target = f
        .call(
            owner.clone(),
            "calternal-chat.chats.send",
            json!({"item":uuid::Uuid::now_v7(),"text":item}),
            None,
        )
        .await
        .unwrap_err();
    assert_eq!(wrong_target.code, ErrorCode::NotFound);
    let guessed_target = f
        .call(
            owner.clone(),
            "calternal-chat.chats.send",
            json!({"chat":item,"text":"No aliases"}),
            None,
        )
        .await
        .unwrap_err();
    assert_eq!(guessed_target.code, ErrorCode::InvalidInput);
    let input = json!({"item":item,"text":"Hello"});
    eprintln!("CODED_APPEND_BEGIN");
    let first = f
        .call(
            owner.clone(),
            "calternal-chat.chats.send",
            input.clone(),
            Some("gesture"),
        )
        .await
        .unwrap();
    eprintln!("CODED_APPEND_END");
    assert_eq!(
        f.call(
            owner.clone(),
            "calternal-chat.chats.send",
            input,
            Some("gesture")
        )
        .await
        .unwrap(),
        first
    );
    let version = f
        .call(owner.clone(), "s.read", json!({"item":item}), None)
        .await
        .unwrap();
    assert_eq!(version["records"].as_array().unwrap().len(), 2);
    let anchor = first["changes"][0]["anchor"].as_str().unwrap();
    assert_eq!(
        first["changes"][0]["link"],
        format!("[Record](<Chats/A%20small%20chat/chat.md#^{anchor}>)")
    );
    assert_eq!(version["records"][1]["author"], json!(f.owner));
    assert_eq!(version["records"][1]["body"], "Hello");
    let error = f
        .call(
            owner.clone(),
            "calternal-chat.chats.send",
            json!({"item":item,"text":"Changed input"}),
            Some("gesture"),
        )
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::Conflict);
    f.call(
        owner.clone(),
        "calternal-chat.chats.rename",
        json!({"item":item,"title":"Renamed"}),
        None,
    )
    .await
    .unwrap();
    let read = f
        .call(owner.clone(), "s.read", json!({"item":item}), None)
        .await
        .unwrap();
    assert_eq!(read["fields"]["title"], "Renamed");
    let denied = f
        .call(
            owner,
            "calternal-chat.chats.undeclared",
            json!({"item":item}),
            None,
        )
        .await
        .unwrap_err();
    assert_eq!(denied.code, ErrorCode::Forbidden);
}

fn observer(root: &Path) {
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
            } } }]);
            const created = receipt.changes[0].id;
            await s.state.set(created, "seen", true);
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
async fn child_exit_cannot_leave_half_of_a_real_write() {
    let f = Fixture::new().await;
    let bundle = tempfile::tempdir().unwrap();
    fn copy(source: &Path, destination: &Path) {
        std::fs::create_dir_all(destination).unwrap();
        for entry in std::fs::read_dir(source).unwrap() {
            let entry = entry.unwrap();
            let target = destination.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                copy(&entry.path(), &target);
            } else {
                std::fs::copy(entry.path(), target).unwrap();
            }
        }
    }
    copy(&checkout().join("plugins-v2/calternal-chat"), bundle.path());
    let kind = bundle.path().join("kinds/chats.md");
    let kind_text = std::fs::read_to_string(&kind).unwrap();
    std::fs::write(
        kind,
        kind_text.replace(
            "  rename: code",
            "  crash: code\n    inputs:\n      item: link(chats), required\n  rename: code",
        ),
    )
    .unwrap();
    use std::io::Write;
    std::fs::OpenOptions::new()
        .append(true)
        .open(bundle.path().join("operations.ts"))
        .unwrap()
        .write_all(
            br#"
            export const crash = on.call("chats.crash", async ({ item }: {item: ItemId}, s) => {
                await Promise.all([
                    s.write([
                        { change: { item, fields: { archived: true } } },
                        { "append record": { item, record: { body: "All or nothing" } } }
                    ]),
                    new Promise(() => setTimeout(() => process.exit(23), 20))
                ]);
            });
        "#,
        )
        .unwrap();
    f.install(bundle.path().to_owned()).await.unwrap();
    let item = f.chat().await;
    let error = f
        .call(
            f.owner.into(),
            "calternal-chat.chats.crash",
            json!({"item":item}),
            Some("crash"),
        )
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::Unavailable);
    let data = f
        .call(f.owner.into(), "s.read", json!({"item":item}), None)
        .await
        .unwrap();
    assert_eq!(
        data["records"].as_array().unwrap().len(),
        usize::from(data["fields"]["archived"] == true)
    );
    f.call(
        f.owner.into(),
        "calternal-chat.chats.rename",
        json!({"item":item,"title":"Recovered"}),
        None,
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn chat_harness_refusal_reuses_the_record_receipt() {
    let f = Fixture::new().await;
    f.install(checkout().join("plugins-v2/calternal-chat"))
        .await
        .unwrap();
    let item = f.chat().await;
    for _ in 0..2 {
        let error = f.call(f.owner.into(), "calternal-chat.chats.send",
            json!({"item":item,"text":"For the harness","harness":"calternal-chat-claude-code.runs.start"}),
            Some("send-start")).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::Forbidden);
    }
    let data = f
        .call(f.owner.into(), "s.read", json!({"item":item}), None)
        .await
        .unwrap();
    assert_eq!(data["records"].as_array().unwrap().len(), 1);
}

fn harness_bundle(root: &Path, plugin: &str, title: &str, fills_chat_slot: bool) {
    let fill = if fills_chat_slot {
        "fills:\n  calternal-chat:harness: operation runs.start, as \"Test harness\"\n"
    } else {
        ""
    };
    std::fs::write(
        root.join("plugin.md"),
        format!("---\nplugin: {plugin}\nname: {title}\nversion: 1.0.0\nformat: 1\n{fill}---\n"),
    )
    .unwrap();
    std::fs::create_dir(root.join("kinds")).unwrap();
    std::fs::write(
        root.join("kinds/runs.md"),
        format!("---\nkind: runs\nname: Run\nformat: 1\nfolder: {title}\neditable: operations\nfields:\n  title: text, required\noperations:\n  add: title\n  start: code\n  other: code\n---\nRecords which operation was called.\n"),
    ).unwrap();
    std::fs::write(
        root.join("operations.ts"),
        format!(r#"
          import {{ on }} from "@calternal/plugin-sdk";
          export const start = on.call("runs.start", async ({{ prompt }}: {{ prompt: string }}, s) =>
              s.write([{{ add: {{ kind: "{plugin}.runs", fields: {{ title: prompt }} }} }}]));
          export const other = on.call("runs.other", async (_, s) =>
              s.write([{{ add: {{ kind: "{plugin}.runs", fields: {{ title: "wrong operation" }} }} }}]));
        "#),
    ).unwrap();
}

#[tokio::test]
async fn coded_gesture_binds_slot_selection_before_delivery() {
    let f = Fixture::new().await;
    f.install(checkout().join("plugins-v2/calternal-chat"))
        .await
        .unwrap();
    let selected = tempfile::tempdir().unwrap();
    harness_bundle(
        selected.path(),
        "selected-harness",
        "Selected harness",
        true,
    );
    f.install(selected.path().to_owned()).await.unwrap();
    let catalog = f
        .call(f.owner.into(), "s.declarations", json!({}), None)
        .await
        .unwrap();
    let plugins = catalog["plugins"].as_array().unwrap();
    let chat_plugin = plugins
        .iter()
        .find(|plugin| plugin["id"] == "calternal-chat")
        .unwrap();
    let provider = plugins
        .iter()
        .find(|plugin| plugin["id"] == "selected-harness")
        .unwrap();
    assert_eq!(
        chat_plugin["slots"]["harness"]["fillers"][0]["label"],
        "Test harness"
    );
    assert_eq!(
        provider["fills"]["calternal-chat:harness"]["label"],
        "Test harness"
    );
    let neighbor = tempfile::tempdir().unwrap();
    harness_bundle(neighbor.path(), "neighbor", "Neighbor", false);
    f.install(neighbor.path().to_owned()).await.unwrap();
    let chat = f.chat().await;

    let send = |key, filler: Option<&str>, hint: Option<&str>| {
        let mut envelope = json!({
            "call":"calternal-chat.chats.send",
            "idempotency_key":key,
            "input":{"item":chat,"text":"For the selected harness"}
        });
        if let Some(filler) = filler {
            envelope["slot_selection"] = json!({"slot":"harness","filler":filler});
        }
        if let Some(hint) = hint {
            envelope["input"]["harness"] = json!(hint);
        }
        f.host.clone().trusted_call(
            f.owner.into(),
            f.space,
            serde_json::from_value(envelope).unwrap(),
        )
    };

    let receipt = send("selected", Some("selected-harness"), None)
        .await
        .unwrap();
    assert_eq!(
        send("selected", Some("selected-harness"), None)
            .await
            .unwrap(),
        receipt
    );
    assert_eq!(
        send("selected", None, None).await.unwrap_err().code,
        ErrorCode::Conflict
    );
    for (key, filler, hint) in [
        ("non-filler", Some("neighbor"), Some("neighbor.runs.start")),
        (
            "different-operation",
            Some("selected-harness"),
            Some("selected-harness.runs.other"),
        ),
        (
            "plugin-input-only",
            None,
            Some("selected-harness.runs.start"),
        ),
    ] {
        let error = send(key, filler, hint).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::Forbidden, "{key}");
    }

    let runs = f
        .call(
            f.owner.into(),
            "s.query",
            json!({"from":"selected-harness.runs"}),
            None,
        )
        .await
        .unwrap();
    assert_eq!(runs["rows"].as_array().unwrap().len(), 1);
    assert_eq!(
        runs["rows"][0]["fields"]["title"],
        receipt["changes"][0]["link"]
    );
    let neighbor = f
        .call(
            f.owner.into(),
            "s.query",
            json!({"from":"neighbor.runs"}),
            None,
        )
        .await
        .unwrap();
    assert!(neighbor["rows"].as_array().unwrap().is_empty());
}

#[path = "coded/runs.rs"]
mod runs;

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
            json!({"op":"set","item":item,"key":key,"value":value,"base":(key == "draft").then_some(0)}),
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

#[path = "coded/extensions.rs"]
mod extensions;
