use super::*;

#[test]
fn owner_refusals_use_checked_inputs_before_publication() {
    let f = Fixture::new();
    let tasks = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../plugins-v2/calternal-tasks");
    f.host
        .install_local(f.owner, f.space, &tasks, true)
        .unwrap();
    let extra = tempfile::tempdir().unwrap();
    std::fs::write(
        extra.path().join("plugin.md"),
        "---\nplugin: guard\nname: Guard\nversion: 1.0.0\nformat: 1\nrefuses:\n  [calternal-tasks.tasks.change]:\n    title = \"Blocked\", \"Choose a different title.\"\n  [calternal-tasks.tasks.remove]:\n    yes, \"Keep this task.\"\n  [calternal-chat.chats.rename]:\n    title = \"Blocked\", \"Choose a different chat name.\"\n---\n",
    ).unwrap();
    f.host
        .install_local(f.owner, f.space, extra.path(), false)
        .unwrap();
    let chat = f.add();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let catalog = f.shell("s.declarations", json!({}));
    assert_eq!(catalog["plugins"][2]["refusals"][0]["enabled"], true);
    let item = f.shell("s.write", json!({"changes":[{"op":"add","kind":"calternal-tasks.tasks","fields":{"title":"Current"}}]}))["changes"][0]["id"].clone();
    let write = json!({"changes":[{"op":"change","item":item,"fields":{"title":"Blocked"}}]});
    let invalid = json!({"changes":[{"op":"change","item":item,"fields":{"title":3}}]});
    assert_eq!(
        f.call(f.owner.into(), "s.write", invalid, None)
            .unwrap_err()
            .code,
        ErrorCode::InvalidInput
    );
    let error = f
        .call(f.owner.into(), "s.write", write.clone(), None)
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::Forbidden);
    assert_eq!(error.message, "Guard: \"Choose a different title.\"");
    assert_eq!(
        f.shell("s.read", json!({"item":item}))["fields"]["title"],
        "Current"
    );
    assert_eq!(
        f.call(
            Actor::plugin(f.owner, "guard"),
            "s.refusals.set",
            json!({"plugin":"guard","index":0,"enabled":false}),
            None
        )
        .unwrap_err()
        .code,
        ErrorCode::Forbidden
    );
    f.shell(
        "s.refusals.set",
        json!({"plugin":"guard","index":0,"enabled":false}),
    );
    let Fixture {
        root,
        auth,
        host,
        owner,
        space,
        ..
    } = f;
    drop(host);
    let host = Host::new(root.path().into(), auth, 7).unwrap();
    let host = std::sync::Arc::new(host);
    let coded = |title| {
        runtime.block_on(host.clone().trusted_call(
            owner.into(),
            space,
            Call {
                call: "calternal-chat.chats.rename".into(),
                input: json!({"item":chat,"title":title}),
                idempotency_key: None,
                slot_selection: None,
            },
        ))
    };
    let error = coded("Blocked").unwrap_err();
    assert_eq!(error.code, ErrorCode::Forbidden);
    assert_eq!(error.message, "Guard: \"Choose a different chat name.\"");
    assert_eq!(coded("Allowed").unwrap_err().code, ErrorCode::Unavailable);
    let call = |input| {
        host.call(
            owner.into(),
            space,
            Call {
                call: "s.write".into(),
                input,
                idempotency_key: None,
                slot_selection: None,
            },
        )
    };
    call(write).unwrap();
    call(json!({"changes":[{"op":"remove","item":item}]})).unwrap();
}
