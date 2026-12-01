//! Exercise composer inputs, quote verification and selected fillers in the real worker.

use super::*;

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

    let (_, credential) = f.browser_credential().await;
    let send = |key: Option<&str>, filler: Option<&str>, hint: Option<&str>| {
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
        f.host.clone().session_call(
            &credential,
            f.space,
            serde_json::from_value(envelope).unwrap(),
        )
    };

    assert_eq!(
        send(None, Some("selected-harness"), None)
            .await
            .unwrap_err()
            .code,
        ErrorCode::InvalidInput
    );

    let receipt = send(Some("selected"), Some("selected-harness"), None)
        .await
        .unwrap();
    assert_eq!(
        send(Some("selected"), Some("selected-harness"), None)
            .await
            .unwrap(),
        receipt
    );
    assert_eq!(
        send(Some("selected"), None, None).await.unwrap_err().code,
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
        let error = send(Some(key), filler, hint).await.unwrap_err();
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
