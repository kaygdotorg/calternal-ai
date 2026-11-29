//! Regressions for the ordering of run authority and persistent host effects.
use super::*;
use crate::worker_calls::Chain;
use calternal_auth::{Auth, AuthConfig};

fn call(name: &str, input: Value) -> Call {
    Call {
        call: name.into(),
        input,
        idempotency_key: None,
        slot_selection: None,
    }
}

#[tokio::test]
async fn stop_fences_a_queued_callback_before_persistent_publication() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().to_owned();
    let (host, owner, space, item) = tokio::task::spawn_blocking(move || {
        let auth = Auth::open(
            &path.join("auth"),
            AuthConfig::new("http://localhost").unwrap(),
        )
        .unwrap();
        let owner = crate::block_on(auth.create("Owner")).unwrap().unwrap().id;
        let space = auth
            .spaces()
            .list(owner)
            .unwrap()
            .into_iter()
            .find(|space| space.personal)
            .unwrap()
            .id;
        let backend = Arc::new(PodmanBackend::new("podman", path.join("runs"), "unused"));
        let host = Arc::new(Host::new(path, auth, 7).unwrap()).with_podman_runs(backend, "unused");
        let bundle = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../plugins-v2/calternal-chat");
        host.install_local(owner, space, &bundle, true).unwrap();
        let created = host.call(Actor::account(owner), space, call("s.write", json!({
            "changes":[{"op":"add","kind":"calternal-chat.chats","fields":{"title":"Target"}}]
        }))).unwrap();
        let item: Uuid = serde_json::from_value(created["changes"][0]["id"].clone()).unwrap();
        (host, owner, space, item)
    })
    .await
    .unwrap();
    let id = Uuid::now_v7();
    let grant = RunScopeGrant { id, space, item };
    let actor = Actor::run(owner, "calternal-chat", id);
    let started_by = Actor::plugin(owner, "calternal-chat");
    host.run_storage(started_by.clone(), space, move |storage| {
        storage.runs.entries.push_back(Arc::new(Run {
            grant,
            actor: started_by,
            target_kind: "calternal-chat.chats".into(),
            cancelled: watch::channel(false).0,
            log: Log::default(),
            notify: storage.runs.logs.clone(),
            stopped: AtomicBool::new(false),
            sends: AsyncMutex::default(),
        }));
        Ok(())
    })
    .await
    .unwrap();

    let mut chain = Chain::default();
    chain.run = Some(grant);
    let queued = host.clone().dispatch(
        actor,
        space,
        call(
            "s.write",
            json!({"changes":[{"op":"append record","item":item,"record":{"body":"Late reply"}}]}),
        ),
        chain,
    );
    let owner = Actor::account(owner);
    host.clone()
        .run_stop(owner.clone(), space, json!({"id":id}), None)
        .await
        .unwrap();
    assert_eq!(queued.await.unwrap_err().code, ErrorCode::NotFound);
    let current = host
        .trusted_call(owner, space, call("s.read", json!({"item":item})))
        .await
        .unwrap();
    assert_eq!(current["records"], json!([]));
}

#[test]
fn scoped_route_checks_every_target_before_dispatch() {
    let grant = RunScopeGrant {
        id: Uuid::now_v7(),
        space: SpaceId::new(),
        item: Uuid::now_v7(),
    };
    let actor = Actor::run(calternal_types::AccountId::new(), "harness", grant.id);
    let other = Uuid::now_v7();
    for (call, input) in [
        ("s.read", json!({"item":other})),
        (
            "s.state",
            json!({"item":other,"op":"get","key":"read through"}),
        ),
        ("s.query", json!({"from":"example.entries"})),
        (
            "example.entries.publish",
            json!({"item":other,"text":"outside"}),
        ),
        (
            "s.write",
            json!({"changes":[{"op":"append record","item":grant.item},{"op":"append record","item":other}]}),
        ),
    ] {
        let call = Call {
            call: call.into(),
            input,
            idempotency_key: None,
            slot_selection: None,
        };
        assert_eq!(
            grant.check(&actor, grant.space, &call).unwrap_err().code,
            ErrorCode::Forbidden
        );
    }
    let read = Call {
        call: "s.read".into(),
        input: json!({"item":grant.item}),
        idempotency_key: None,
        slot_selection: None,
    };
    assert!(grant.check(&actor, grant.space, &read).is_ok());
    assert!(
        grant
            .check(&Actor::account(actor.account), grant.space, &read)
            .is_err()
    );
    assert!(grant.check(&actor, SpaceId::new(), &read).is_err());
}

#[tokio::test]
async fn reopened_host_stores_one_interruption_notice_and_terminal_log() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().to_owned();
    let id = Uuid::now_v7();
    let (auth, owner, space, item) = tokio::task::spawn_blocking(move || {
        let auth = Auth::open(
            &path.join("auth"),
            AuthConfig::new("http://localhost").unwrap(),
        )
        .unwrap();
        let owner = crate::block_on(auth.create("Owner")).unwrap().unwrap().id;
        let space = auth
            .spaces()
            .list(owner)
            .unwrap()
            .into_iter()
            .find(|space| space.personal)
            .unwrap()
            .id;
        let host = Host::new(path, auth.clone(), 7).unwrap();
        host.install_local(
            owner,
            space,
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../plugins-v2/calternal-chat"),
            true,
        )
        .unwrap();
        let added = host.call(owner.into(), space, call("s.write", json!({
            "changes":[{"op":"add","kind":"calternal-chat.chats","fields":{"title":"Target"}}]
        }))).unwrap();
        let item: Uuid = serde_json::from_value(added["changes"][0]["id"].clone()).unwrap();
        host.with_space(&owner.into(), space, |storage| {
            let receipt = storage
                .receipt("test-run-start", Some("gesture"), b"start")?
                .unwrap();
            storage.runs.insert_test_run(
                id,
                space,
                item,
                Actor::plugin(owner, "calternal-chat"),
                "calternal-chat.chats".into(),
            );
            let run = storage.runs.find(id)?.clone();
            recovery::save_start(
                storage,
                &run,
                &receipt,
                &json!({"id":id,"status":"running"}),
            )
        })
        .unwrap();
        (auth, owner, space, item)
    })
    .await
    .unwrap();
    for _ in 0..2 {
        let host = Arc::new(Host::new(root.path().to_owned(), auth.clone(), 7).unwrap());
        let batch = host
            .run_log(owner.into(), space, id, Some(12))
            .await
            .unwrap();
        let batch = serde_json::to_value(batch).unwrap();
        assert_eq!(batch["stopped"], true);
        assert_eq!(
            batch["chunks"][0]["error"],
            "The host restarted and stopped this agent run."
        );
        let read = host
            .trusted_call(owner.into(), space, call("s.read", json!({"item":item})))
            .await
            .unwrap();
        assert_eq!(read["records"].as_array().unwrap().len(), 1);
        assert_eq!(
            read["records"][0]["body"],
            "The host restarted and stopped this agent run."
        );
    }
}
