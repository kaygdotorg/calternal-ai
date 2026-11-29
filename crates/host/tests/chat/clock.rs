use super::*;

#[test]
fn query_and_detail_use_the_supplied_civil_day() {
    let f = Fixture::new();
    let tasks = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../plugins-v2/calternal-tasks");
    f.host
        .install_local(f.owner, f.space, &tasks, true)
        .unwrap();
    let kind = "calternal-tasks.tasks";
    let now = time::OffsetDateTime::now_utc();
    let west = now
        .to_offset(time::UtcOffset::from_hms(-12, 0, 0).unwrap())
        .date()
        .to_string();
    let east = now
        .to_offset(time::UtcOffset::from_hms(14, 0, 0).unwrap())
        .date()
        .to_string();
    let add = |title, due| {
        f.shell(
            "s.write",
            json!({"changes":[{"op":"add","kind":kind,"fields":{"title":title,"due":due}}]}),
        )["changes"][0]["id"]
            .clone()
    };
    let older = add("West", &west);
    let newer = add("East", &east);
    let query =
        |date, zone| json!({"from":kind,"where":"due = today()","clock":{"date":date,"zone":zone}});
    let rows = |date, zone| f.shell("s.query", query(date, zone))["rows"].clone();
    assert_eq!(rows(&west, "Etc/GMT+12")[0]["id"], older);
    assert_eq!(rows(&east, "Pacific/Kiritimati")[0]["id"], newer);
    let read = f.shell(
        "s.read",
        json!({"item":older,"clock":{"date":east,"zone":"Pacific/Kiritimati"}}),
    );
    assert_eq!(read["computed"]["overdue"], true);
    for input in [query(&east, "Etc/GMT+12"), query(&east, "Mars/Olympus")] {
        assert_eq!(
            f.call(f.owner.into(), "s.query", input, None)
                .unwrap_err()
                .code,
            ErrorCode::InvalidInput
        );
    }
    let Fixture {
        root,
        auth,
        host,
        owner,
        space,
        ..
    } = f;
    drop(host);
    let reopened = Host::new(root.path().into(), auth, 7).unwrap();
    let stored = reopened
        .call(
            owner.into(),
            space,
            Call {
                call: "s.query".into(),
                input: json!({"from":kind,"where":"due = today()"}),
                idempotency_key: None,
                slot_selection: None,
            },
        )
        .unwrap();
    assert_eq!(stored["rows"][0]["id"], newer);
}
