//! Exercise the revision 11 wire through the host call routes.

use super::*;

#[test]
fn typed_catalogue_preserves_view_order_and_qualified_targets() {
    let f = Fixture::new();
    let reply = f.call("s.declarations", Value::Null, None).unwrap();
    let plugins = reply["catalogue"]["plugins"].as_array().unwrap();
    let plugin = plugins
        .iter()
        .find(|node| node["id"] == "calternal-reading-list")
        .unwrap();
    let kind = &plugin["kinds"][0];
    assert_eq!(kind["id"], "calternal-reading-list.reading");
    assert_eq!(kind["fields"][0]["id"], "title");
    assert_eq!(kind["fields"][1]["id"], "url");
    let collection = plugin["collections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["id"] == "calternal-reading-list:collections/all")
        .unwrap();
    assert_eq!(collection["views"][0]["type"], "list");
    assert_eq!(
        collection["views"][0]["columns"][0]["source"]["id"],
        "title"
    );
    assert_eq!(collection["views"][1]["type"], "board");
    assert_eq!(collection["views"][1]["lanes"][0]["key"], false);
    assert_eq!(collection["views"][1]["lanes"][1]["key"], true);
    assert_eq!(collection["views"][1]["lanes"][2]["key"], Value::Null);
    assert_eq!(collection["views"][1]["lanes"][2]["label"], "Empty");
    let query = f
        .call("s.query", json!({"collection":collection["id"]}), None)
        .unwrap();
    assert_eq!(query["rows"], json!([]));
}

#[test]
fn typed_values_keep_decimals_money_and_civil_types() {
    let f = Fixture::new();
    let bundle = tempfile::tempdir().unwrap();
    std::fs::create_dir(bundle.path().join("kinds")).unwrap();
    std::fs::write(
        bundle.path().join("plugin.md"),
        "---\nplugin: exact\nname: Exact values\nversion: 1.0.0\nformat: 1\n---\n",
    )
    .unwrap();
    std::fs::write(
        bundle.path().join("kinds/samples.md"),
        r#"---
kind: samples
name: Sample
format: 1
folder: Samples
editable: outside
fields:
  exact: number
  money: money EUR
  nested: list(list(number))
  tags: tags
  date: date
  floating: time
  instant: time
  enabled: yes/no
  word: text
  day: date, default today
  shown: = today()
---
A sample with exact values.
"#,
    )
    .unwrap();
    std::fs::create_dir(bundle.path().join("collections")).unwrap();
    std::fs::write(
        bundle.path().join("collections/all.md"),
        "---\ncollection: all\ntitle: All\nformat: 1\nfrom: samples\ngroup: if(enabled != empty, enabled, word)\ntotals:\n  first: = 1\n  count\nviews:\n  table: date, word\n  board: enabled\n---\n",
    ).unwrap();
    std::fs::write(
        bundle.path().join("collections/tagged.md"),
        "---\ncollection: tagged\ntitle: Tagged\nformat: 1\nfrom: samples\ngroup: tags\nviews:\n  list: []\n---\n",
    ).unwrap();
    f.host
        .install_local(f.owner, f.space, bundle.path(), false)
        .unwrap();
    let id = f.add(
        "exact.samples",
        json!({
            "exact":"9007199254740993","money":"12.50 EUR",
            "nested":[["9007199254740993","0.125"]],"tags":["work/now","work"],
            "date":"2026-11-29", "floating":"2026-11-29T09:00:00",
            "instant":"2026-11-29T09:00:00-05:00","enabled":false,"word":"false",
        }),
        "",
    );
    let today = time::OffsetDateTime::now_utc().date().to_string();
    let clock = json!({"date":today,"zone":"UTC"});
    let read = f
        .call("s.read", json!({"item":id,"clock":clock}), None)
        .unwrap();
    let query = f.query(json!({"from":"exact.samples","clock":clock}));
    let row = &query["rows"][0];
    assert_eq!(read["values"], row["values"]);
    assert_eq!(read["computedValues"], row["computedValues"]);
    assert_eq!(row["computedValues"]["shown"], today);
    let values = &row["values"];
    assert_eq!(values["exact"], "9007199254740993");
    assert_eq!(values["money"], "12.5 EUR");
    assert_eq!(values["nested"], json!([["9007199254740993", "0.125"]]));
    assert_eq!(values["tags"], json!(["work/now", "work"]));
    assert_eq!(values["date"], "2026-11-29");
    assert_eq!(values["floating"], "2026-11-29T09:00:00");
    assert_eq!(values["instant"], "2026-11-29T09:00:00-05:00");
    assert_eq!(values["enabled"], false);
    assert_eq!(values["word"], "false");
    let tags = f.query(json!({"collection":"exact:collections/tagged","clock":clock}));
    assert_eq!(tags["grouping"].as_array().unwrap().len(), 2);
    assert_eq!(
        tags["rows"][0]["groupIds"],
        json!([tags["grouping"][0]["id"], tags["grouping"][1]["id"]])
    );
    f.add("exact.samples", json!({"word":"false"}), "");
    f.add("exact.samples", json!({}), "");
    let query = f.query(json!({"collection":"exact:collections/all","clock":clock}));
    let groups = query["grouping"].as_array().unwrap();
    assert_eq!(groups.len(), 3);
    let keys = groups
        .iter()
        .map(|group| group["key"].clone())
        .collect::<Vec<_>>();
    assert!(keys.contains(&json!({"type":"yes/no","value":false})));
    assert!(keys.contains(&json!({"type":"text","value":"false"})));
    assert!(keys.contains(&json!({"type":"empty","value":null})));
    let row = query["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == id)
        .unwrap();
    assert_eq!(
        row["cells"]["table-1"],
        json!({"c1":"2026-11-29","c2":"false"})
    );
    let lanes = &query["boards"][0]["lanes"];
    assert_eq!(lanes[0]["count"], 1);
    assert_eq!(lanes[1]["count"], 0);
    assert_eq!(lanes[2]["count"], 2);
    assert_eq!(lanes[2]["key"], Value::Null);
    assert_eq!(row["laneIds"]["board-1"], lanes[0]["id"]);
    assert_eq!(query["orderedTotals"][0]["id"], "first");
    assert_eq!(query["orderedTotals"][1]["value"], "3");
}

#[test]
fn checked_actions_keep_empty_creation_and_use_declared_targets() {
    let f = Fixture::new();
    let bundle = tempfile::tempdir().unwrap();
    std::fs::create_dir(bundle.path().join("kinds")).unwrap();
    std::fs::write(
        bundle.path().join("plugin.md"),
        "---\nplugin: empty-form\nname: Empty Form\nversion: 1.0.0\nformat: 1\n---\n",
    )
    .unwrap();
    std::fs::write(
        bundle.path().join("kinds/cards.md"),
        "---\nkind: cards\nname: Card\nformat: 1\nfolder: Cards\neditable: operations\nfields:\n  label: text\noperations:\n  add: []\n---\nA card with an empty creation form.\n",
    )
    .unwrap();
    f.host
        .install_local(f.owner, f.space, bundle.path(), false)
        .unwrap();
    let reply = f.call("s.declarations", Value::Null, None).unwrap();
    let plugins = reply["catalogue"]["plugins"].as_array().unwrap();
    let plugin = plugins
        .iter()
        .find(|node| node["id"] == "empty-form")
        .unwrap();
    let add = &plugin["kinds"][0]["operations"][0];
    assert_eq!(add["inputs"], json!([]));
    assert_eq!(add["invocation"]["writable"], json!([]));
    let empty = f.query(json!({"from":"empty-form.cards"}));
    assert_eq!(
        empty["creationApplicability"]["empty-form.cards.add"]["allowed"],
        true
    );
    let refused = f
        .call(
            "s.write",
            json!({"changes":[{
                "op":"add","kind":"empty-form.cards","fields":{"label":"An undeclared input"}
            }]}),
            None,
        )
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::Forbidden);
    f.add("empty-form.cards", json!({}), "");
    let task = f.add(TASK, json!({"title":"Finish from the typed action"}), "");
    let row = f.read(&task);
    assert_eq!(
        row["applicability"]["calternal-tasks.tasks.done"]["allowed"],
        true
    );
    f.write(json!({"op":"perform","item":task,"operation":"calternal-tasks.tasks.done","fields":{},"base":row["version"]}));
    let done = f.read(&task);
    assert_eq!(done["values"]["status"], "done");
    assert!(done["values"]["completed"].is_string());
    assert_eq!(
        done["applicability"]["calternal-tasks.tasks.done"]["allowed"],
        false
    );
    let chat = f.add("calternal-chat.chats", json!({"title":"Checked state"}), "");
    let request =
        json!({"op":"perform","item":chat,"operation":"calternal-chat.chats.pin","fields":{}});
    assert_eq!(
        f.call("s.state", request.clone(), None).unwrap()["value"],
        true
    );
    assert!(f.call("s.state", request, None).is_err());
}

#[test]
fn records_project_verified_links_and_authorized_section_quotes() {
    let f = Fixture::new();
    let bundle = tempfile::tempdir().unwrap();
    std::fs::create_dir(bundle.path().join("kinds")).unwrap();
    std::fs::write(
        bundle.path().join("plugin.md"),
        "---\nplugin: transcript\nname: Transcript\nversion: 1.0.0\nformat: 1\n---\n",
    )
    .unwrap();
    std::fs::write(
        bundle.path().join("kinds/entries.md"),
        r#"---
kind: entries
name: Entry
format: 1
folder: Records
editable: outside
fields:
  title: text, required
records:
  reply: link(entries records)
state:
  latest: record anchor
  bookmark: record anchor
read position: state.latest
page: title, records(quote reply), body, records(reply)
operations:
  append record: reply
  change record: reply, within 48h
---
Ordered transcript sections.
"#,
    )
    .unwrap();
    f.host
        .install_local(f.owner, f.space, bundle.path(), false)
        .unwrap();
    let first = f.add("transcript.entries", json!({"title":"First"}), "");
    let second = f.add("transcript.entries", json!({"title":"Second"}), "");
    let initial = f.write(
        json!({"op":"append record","item":first,"record":{"fields":{},"body":"A readable quote"}}),
    );
    let link = initial["changes"][0]["link"].clone();
    f.write(json!({"op":"append record","item":second,"record":{"fields":{"reply":link},"body":"A response"}}));
    let next = f.write(
        json!({"op":"append record","item":first,"record":{"fields":{},"body":"Another record"}}),
    );
    let earlier = initial["changes"][0]["anchor"].clone();
    let later = next["changes"][0]["anchor"].clone();
    let state = |item: &Value, key: &str, anchor: &Value| {
        f.call(
            "s.state",
            json!({"op":"set","item":item,"key":key,"value":anchor}),
            None,
        )
    };
    assert!(state(&second, "latest", &earlier).is_err());
    assert_eq!(state(&first, "latest", &later).unwrap()["advanced"], true);
    assert_eq!(
        state(&first, "latest", &earlier).unwrap()["advanced"],
        false
    );
    assert_eq!(state(&first, "latest", &later).unwrap()["advanced"], false);
    state(&first, "bookmark", &earlier).unwrap();
    assert_eq!(f.read(&first)["stateValues"]["bookmark"], earlier);
    assert_eq!(f.read(&first)["stateValues"]["latest"], later);
    let view = f.read(&second);
    let record = &view["records"][0];
    assert_eq!(record["type"], "verified");
    assert_eq!(record["item"], second);
    assert_eq!(record["displayAuthor"], "Owner");
    assert_eq!(record["excerpt"], "A response");
    assert_eq!(
        record["applicability"]["transcript.entries.change record"]["allowed"],
        true
    );
    assert_eq!(
        record["applicability"]["transcript.entries.remove record"]["allowed"],
        true
    );
    assert_eq!(
        record["quotePreviews"]["section-2"],
        json!({
            "status":"available","author":"Owner","link":link,"excerpt":"A readable quote"
        })
    );
    assert!(record["quotePreviews"]["section-4"].is_null());
    f.write(json!({"op":"remove","item":first}));
    let view = f.read(&second);
    assert_eq!(
        view["records"][0]["quotePreviews"]["section-2"],
        json!({"status":"unavailable"})
    );
}

#[test]
fn draft_uses_the_loaded_revision_for_each_device() {
    let f = Fixture::new();
    let item = f.add("calternal-chat.chats", json!({"title":"Bound draft"}), "");
    let set = |base, value: Value| {
        f.call(
            "s.state",
            json!({
                "op":"set","item":item,"key":"draft","value":value,"base":base
            }),
            None,
        )
    };
    assert_eq!(f.read(&item)["stateRevisions"]["draft"], 0);
    assert_eq!(set(0, json!("First device")).unwrap()["revision"], 1);
    assert_eq!(
        set(0, json!("Second device")).unwrap_err().code,
        ErrorCode::Conflict
    );
    assert_eq!(f.read(&item)["stateValues"]["draft"], "First device");
    assert_eq!(set(1, Value::Null).unwrap()["revision"], 2);
    assert_eq!(
        set(1, json!("Stale")).unwrap_err().code,
        ErrorCode::Conflict
    );
    assert_eq!(f.read(&item)["stateRevisions"]["draft"], 2);
}
