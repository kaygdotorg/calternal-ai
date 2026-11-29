use super::*;

#[test]
fn task_extension_projects_and_changes_its_own_fields() {
    let f = Fixture::new();
    let tasks = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../plugins-v2/calternal-tasks");
    f.host
        .install_local(f.owner, f.space, &tasks, true)
        .unwrap();

    let extra = tempfile::tempdir().unwrap();
    std::fs::write(
        extra.path().join("plugin.md"),
        r#"---
plugin: task-review
name: Task Review
icon: check
format: 1
version: 1.0.0
extends:
  [calternal-tasks.tasks]:
    fields:
      reviewed: yes/no
      needs review: = not reviewed, mark
    operations:
      review: set reviewed = yes, menu
    row: + reviewed
    page: + section "Review": reviewed
fills:
  kind [calternal-tasks.tasks] page end: collection review, as "Review queue"
---
"#,
    )
    .unwrap();
    std::fs::create_dir(extra.path().join("collections")).unwrap();
    std::fs::write(extra.path().join("collections/review.md"),
        "---\ncollection: review\ntitle: Review queue\nformat: 1\nfrom: [calternal-tasks.tasks]\nviews:\n  list: title\n---\n",
    ).unwrap();
    f.host
        .install_local(f.owner, f.space, extra.path(), false)
        .unwrap();
    let kind = "calternal-tasks.tasks";
    let item = f.shell(
        "s.write",
        json!({"changes":[{"op":"add","kind":kind,"fields":{"title":"Review me"}}]}),
    )["changes"][0]["id"]
        .clone();
    f.shell(
        "s.write",
        json!({"changes":[{"op":"perform","item":item,"operation":"task-review.review"}]}),
    );
    assert_eq!(
        f.shell("s.read", json!({"item":item}))["fields"]["task-review.reviewed"],
        true
    );
    assert_eq!(
        f.shell("s.query", json!({"from":kind}))["rows"][0]["fields"]["task-review.reviewed"],
        true
    );
    let catalog = f.shell("s.declarations", json!({}));
    let tasks = &catalog["plugins"][1]["kinds"]["tasks"];
    assert_eq!(
        tasks["row"].as_array().unwrap().last().unwrap(),
        "task-review.reviewed"
    );
    assert_eq!(
        tasks["operations"]["task-review.review"]["placement"],
        json!(["menu"])
    );
    assert_eq!(
        tasks["page"].as_array().unwrap().last().unwrap()["heading"],
        "Review"
    );
    assert_eq!(
        catalog["plugins"][2]["fills"]["kind [calternal-tasks.tasks] page end"]["label"],
        "Review queue"
    );
    let owner_read = f
        .call(
            Actor::plugin(f.owner, "calternal-tasks"),
            "s.read",
            json!({"item":item}),
            None,
        )
        .unwrap();
    assert!(owner_read["fields"].get("task-review.reviewed").is_none());

    let edit = |fields| json!({"changes":[{"op":"change","item":item,"fields":fields}]});
    assert!(
        f.call(
            Actor::plugin(f.owner, "task-review"),
            "s.write",
            edit(json!({"title":"Forbidden"})),
            None
        )
        .is_err()
    );
    assert!(
        f.call(
            Actor::plugin(f.owner, "calternal-tasks"),
            "s.write",
            edit(json!({"task-review.reviewed":false})),
            None
        )
        .is_err()
    );
    f.shell("s.write", edit(json!({"task-review.reviewed":false})));
    let read = f.shell("s.read", json!({"item":item}));
    assert_eq!(read["fields"]["task-review.reviewed"], false);
    assert_eq!(read["computed"]["task-review.needs review"], true);
}

#[test]
fn extension_open_matches_without_creating_an_item() {
    let f = Fixture::new();
    let tasks = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../plugins-v2/calternal-tasks");
    f.host
        .install_local(f.owner, f.space, &tasks, true)
        .unwrap();
    let extra = tempfile::tempdir().unwrap();
    std::fs::write(
        extra.path().join("plugin.md"),
        r#"---
plugin: task-review
name: Task Review
format: 1
version: 1.0.0
extends:
  [calternal-tasks.tasks]:
    fields:
      reviewed: yes/no
    operations:
      open reviewed: open where reviewed, menu
---
"#,
    )
    .unwrap();
    f.host
        .install_local(f.owner, f.space, extra.path(), false)
        .unwrap();
    let kind = "calternal-tasks.tasks";
    let open = || f.shell("calternal-tasks.tasks.task-review.open reviewed", json!({}));
    assert_eq!(open()["rows"], json!([]));
    f.shell("s.write", json!({"changes":[{"op":"add","kind":kind,"fields":{"title":"Reviewed","task-review.reviewed":true}}]}));
    f.shell(
        "s.write",
        json!({"changes":[{"op":"add","kind":kind,"fields":{"title":"Unread"}}]}),
    );
    let rows = open()["rows"].as_array().unwrap().clone();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["fields"]["title"], "Reviewed");
}
