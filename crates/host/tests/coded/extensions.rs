use super::*;

#[tokio::test]
async fn extension_worker_writes_its_fields_and_cannot_write_the_owners() {
    let f = Fixture::new().await;
    f.install(checkout().join("plugins-v2/calternal-tasks"))
        .await
        .unwrap();
    let extra = tempfile::tempdir().unwrap();
    std::fs::write(
        extra.path().join("plugin.md"),
        r#"---
plugin: task-review
name: Task Review
format: 1
version: 1.0.0
reads: calternal-tasks.tasks
extends:
  [calternal-tasks.tasks]:
    fields:
      reviewed: yes/no
    operations:
      review: code, menu
        inputs:
          item: link(calternal-tasks.tasks), required
---
"#,
    )
    .unwrap();
    std::fs::write(extra.path().join("operations.ts"), r#"
        import { on } from "@calternal/plugin-sdk";
        export const review = on.call("calternal-tasks.tasks.review", async ({item}: {item: string}, s) => {
            await s.write([{change: {item, fields: {"task-review.reviewed": true}}}]);
            try {
                await s.write([{change: {item, fields: {title: "Forbidden"}}}]);
            } catch {
                return {authorized: true};
            }
            return {authorized: false};
        });
    "#).unwrap();
    f.install(extra.path().into()).await.unwrap();
    let item = f.call(f.owner.into(), "s.write", json!({"changes":[{"op":"add","kind":"calternal-tasks.tasks","fields":{"title":"Current"}}]}), None)
        .await.unwrap()["changes"][0]["id"].clone();
    let result = f
        .call(
            f.owner.into(),
            "calternal-tasks.tasks.task-review.review",
            json!({"item":item}),
            None,
        )
        .await
        .unwrap();
    assert_eq!(result["authorized"], true);
    let read = f
        .call(f.owner.into(), "s.read", json!({"item":item}), None)
        .await
        .unwrap();
    assert_eq!(read["fields"]["title"], "Current");
    assert_eq!(read["fields"]["task-review.reviewed"], true);
}
