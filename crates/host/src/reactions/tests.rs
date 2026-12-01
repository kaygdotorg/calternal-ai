//! Pure writes have the same replay disposition with and without an outbox.

use super::*;
use crate::Call;
use calternal_auth::{Auth, AuthConfig};
use calternal_types::SpaceId;

#[test]
fn pure_write_replay_does_not_report_a_commit() {
    let root = tempfile::tempdir().unwrap();
    let space = SpaceId::new();
    let auth = Auth::open(
        &root.path().join("auth"),
        AuthConfig::new("http://localhost").unwrap(),
    )
    .unwrap();
    let account = crate::block_on(auth.create("Owner")).unwrap().unwrap().id;

    let mut storage = Space::open(root.path(), space, 86_400_000).unwrap();
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../plugins-v2/calternal-reading-list");
    storage
        .install(crate::installation::bundle(&source).unwrap(), true, None)
        .unwrap();
    let write = || Call {
        call: "s.write".into(),
        input: serde_json::json!({"changes":[{"op":"add","kind":"calternal-reading-list.reading",
            "fields":{"title":"Example","url":"https://example.com"}}]}),
        idempotency_key: Some("gesture".into()),
        slot_selection: None,
    };
    let owner = Actor::account(account);
    let perform = |storage: &mut Space| {
        let write = storage.prepare_write(&owner, write(), None).unwrap();
        let observers = Observations::new(storage, &owner, &Chain::default());
        assert!(observers.is_none());
        crate::write::write(storage, &owner, write, observers).unwrap()
    };
    let first = perform(&mut storage);
    let replay = perform(&mut storage);
    assert_eq!(first.value, replay.value);
    assert!(first.disposition == crate::write::Disposition::Committed);
    assert!(replay.disposition == crate::write::Disposition::Replayed);
}
