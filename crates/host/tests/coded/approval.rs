//! Exercise the approval call and the durable plugin publication together.

use super::*;

#[tokio::test]
async fn exact_owner_approval_is_required_for_install_and_update() {
    let source = tempfile::tempdir().unwrap();
    let path = source.path();
    let plugin = "approval-test";
    let manifest = |version: &str, host: &str| {
        format!(
            "---\nplugin: {plugin}\nname: Approval test\nversion: {version}\nformat: 1\nprograms:\n  test: executable programs/test\nsends out: {host}\n---\n"
        )
    };
    let first = manifest("1.0.0", "api.example.com");
    let second = manifest("1.1.0", "other.example.com");
    let write_manifest = |data: &str| std::fs::write(path.join("plugin.md"), data).unwrap();
    write_manifest(&first);
    std::fs::create_dir(path.join("programs")).unwrap();
    let executable = path.join("programs/test");
    std::fs::write(&executable, b"#!/bin/sh\nexit 0\n").unwrap();

    let f = Fixture::with_extra_source(Some((plugin.into(), path.to_owned()))).await;
    let issue = |actor: Actor, name: &'static str, input: Value| f.call(actor, name, input, None);
    let owner = Actor::account(f.owner);
    let inspect = || issue(owner.clone(), "s.plugins.inspect", json!({"plugin":plugin}));
    let apply = |approval: Value| {
        issue(
            owner.clone(),
            "s.plugins.apply",
            json!({"plugin":plugin,"approval":approval}),
        )
    };
    assert_eq!(
        f.install(path.to_owned()).await.unwrap_err().code,
        ErrorCode::Forbidden
    );
    let reviewed = inspect().await.unwrap();
    assert_eq!(reviewed["approvalRequired"], true);
    assert_eq!(
        reviewed["requested"]["destinations"],
        json!(["api.example.com"])
    );
    assert_eq!(
        reviewed["requested"]["programs"][0]["path"],
        "programs/test"
    );
    let other = Actor::account(f.auth.create("Morgan").await.unwrap().id);
    for (call, input) in [
        ("s.plugins.list", json!({})),
        ("s.plugins.inspect", json!({"plugin":plugin})),
        (
            "s.plugins.apply",
            json!({"plugin":plugin,"approval":reviewed["approval"]}),
        ),
    ] {
        assert_eq!(
            issue(other.clone(), call, input).await.unwrap_err().code,
            ErrorCode::Forbidden,
        );
    }
    assert!(apply(Value::Null).await.is_err());
    assert_eq!(
        issue(
            Actor::plugin(f.owner, plugin),
            "s.plugins.apply",
            json!({"plugin":plugin,"approval":reviewed["approval"]})
        )
        .await
        .unwrap_err()
        .code,
        ErrorCode::Forbidden,
    );
    std::fs::write(&executable, b"#!/bin/sh\nexit 1\n").unwrap();
    assert_eq!(
        apply(reviewed["approval"].clone()).await.unwrap_err().code,
        ErrorCode::Conflict
    );
    apply(inspect().await.unwrap()["approval"].clone())
        .await
        .unwrap();

    write_manifest(&second);
    let reviewed_update = inspect().await.unwrap();
    assert_eq!(
        reviewed_update["current"]["destinations"],
        json!(["api.example.com"])
    );
    assert_eq!(
        reviewed_update["requested"]["destinations"],
        json!(["other.example.com"])
    );
    assert_eq!(
        apply(reviewed["approval"].clone()).await.unwrap_err().code,
        ErrorCode::Conflict
    );
    apply(reviewed_update["approval"].clone()).await.unwrap();

    write_manifest(&first);
    apply(inspect().await.unwrap()["approval"].clone())
        .await
        .unwrap();
    write_manifest(&second);
    assert_eq!(
        apply(reviewed_update["approval"].clone())
            .await
            .unwrap_err()
            .code,
        ErrorCode::Conflict
    );

    let space = f.space;
    let auth = f.auth.clone();
    let root = f._root.path().to_owned();
    drop(f.host);
    let reopened = Arc::new(
        Host::new(root, auth, 7)
            .unwrap()
            .with_plugin_sources([(plugin.into(), path.to_owned())]),
    );
    let reviewed = reopened
        .trusted_call(
            owner.clone(),
            space,
            Call {
                call: "s.plugins.inspect".into(),
                input: json!({"plugin":plugin}),
                idempotency_key: None,
                slot_selection: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(
        reviewed["current"]["destinations"],
        json!(["api.example.com"])
    );
}
