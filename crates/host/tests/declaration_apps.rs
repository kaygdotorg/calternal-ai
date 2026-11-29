//! Install and exercise the shipped declaration-only bundles on the real host.
use calternal_auth::{Auth, AuthConfig};
use calternal_host::{Call, Host};
use calternal_types::{AccountId, Actor, Error, ErrorCode, SpaceId};
use serde_json::{Value, json};
use std::path::PathBuf;

const READING: &str = "calternal-reading-list.reading";
const TASK: &str = "calternal-tasks.tasks";

struct Fixture {
    root: tempfile::TempDir,
    auth: Auth,
    host: Host,
    owner: AccountId,
    space: SpaceId,
}

impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let auth = Auth::open(
            &root.path().join("auth"),
            AuthConfig::new("http://localhost").unwrap(),
        )
        .unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let owner = runtime.block_on(auth.create("Owner")).unwrap().id;
        let space = auth.spaces().list(owner).unwrap()[0].id;
        let host = Host::new(root.path().to_owned(), auth.clone(), 7).unwrap();
        for plugin in [
            "calternal-chat",
            "calternal-reading-list",
            "calternal-tasks",
        ] {
            let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../plugins-v2")
                .join(plugin);
            host.install_local(owner, space, &directory, true)
                .unwrap_or_else(|error| panic!("{plugin}: {error:?}"));
        }
        Self {
            root,
            auth,
            host,
            owner,
            space,
        }
    }

    fn call(&self, name: &str, input: Value, key: Option<&str>) -> Result<Value, Error> {
        self.host.call(
            Actor::account(self.owner),
            self.space,
            Call {
                call: name.into(),
                input,
                idempotency_key: key.map(str::to_owned),
                slot_selection: None,
            },
        )
    }

    fn write(&self, change: Value) -> Value {
        self.call("s.write", json!({"changes":[change]}), None)
            .unwrap()
    }

    fn add(&self, kind: &str, fields: Value, body: &str) -> Value {
        self.write(json!({"op":"add","kind":kind,"fields":fields,"body":body}))["changes"][0]["id"]
            .clone()
    }

    fn query(&self, input: Value) -> Value {
        self.call("s.query", input, None).unwrap()
    }

    fn read(&self, id: &Value) -> Value {
        self.call("s.read", json!({"item":id}), None).unwrap()
    }

    fn reopen(mut self) -> Self {
        drop(self.host);
        self.host = Host::new(self.root.path().to_owned(), self.auth.clone(), 7).unwrap();
        self
    }
}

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
fn reading_list_projects_and_checks_operations_and_search() {
    let f = Fixture::new();
    let catalog = f.call("s.declarations", Value::Null, None).unwrap();
    let plugins = catalog["plugins"].as_array().unwrap();
    assert_eq!(
        plugins
            .iter()
            .map(|plugin| plugin["id"].as_str().unwrap())
            .collect::<Vec<_>>(),
        [
            "calternal-chat",
            "calternal-reading-list",
            "calternal-tasks"
        ]
    );
    assert_eq!(
        plugins[1]["kinds"]["reading"]["search"],
        json!(["title", "site", "body"])
    );
    assert_eq!(
        plugins[1]["kinds"]["reading"]["operations"]["remove"]["form"],
        "remove"
    );
    assert_eq!(
        plugins[1]["collections"]["all"]["views"][1]["columns"],
        json!(["read"])
    );
    assert_eq!(plugins[1]["collections"]["unread"]["icon"], "book");
    assert_eq!(
        plugins[2]["kinds"]["tasks"]["operations"]["done"]["assignments"][1]["computed"],
        true
    );

    let invalid = f
        .call(
            "s.write",
            json!({"changes":[{"op":"add","kind":READING,"fields":{
                "url":"javascript:alert(1)", "title":"Invalid"
            }}]}),
            None,
        )
        .unwrap_err();
    assert_eq!(invalid.code, ErrorCode::InvalidInput);
    let id = f.add(
        READING,
        json!({"url":"https://example.test/private-path", "title":"A saved page"}),
        "A memorable excerpt",
    );
    let unread = json!({"collection":"calternal-reading-list.unread"});
    let row = f.query(unread.clone())["rows"][0].clone();
    assert_eq!(row["computed"]["site"], "example.test");
    assert_eq!(row["when"]["mark read"], true);
    assert!(row["fields"]["added"].as_str().is_some());
    for term in ["SAVED", "example.test", "memorable"] {
        assert_eq!(
            f.query(json!({"from":READING,"search":term}))["rows"][0]["id"],
            id
        );
    }
    assert_eq!(
        f.query(json!({"from":READING,"search":"private-path"}))["rows"],
        json!([])
    );

    let mark = json!({"changes":[{"op":"perform","item":id,"operation":"mark read"}]});
    let result = f.call("s.write", mark.clone(), Some("mark-read")).unwrap();
    assert_eq!(
        f.call("s.write", mark.clone(), Some("mark-read")).unwrap(),
        result
    );
    assert!(f.call("s.write", mark, Some("mark-twice")).is_err());
    assert_eq!(f.query(unread)["rows"], json!([]));
    let f = f.reopen();
    assert_eq!(f.read(&id)["when"]["mark read"], false);
    assert_eq!(f.read(&id)["fields"]["read"], true);

    f.write(json!({"op":"change","item":id,"fields":{"title":"Edited title"}}));
    assert_eq!(f.read(&id)["fields"]["title"], "Edited title");
    f.write(json!({"op":"remove","item":id}));
    assert_eq!(
        f.call("s.read", json!({"item":id}), None).unwrap_err().code,
        ErrorCode::NotFound
    );
}

#[test]
fn tasks_complete_with_one_atomic_patch_and_project_recurrences_and_totals() {
    let f = Fixture::new();
    let yesterday = time::OffsetDateTime::now_utc()
        .date()
        .previous_day()
        .unwrap();
    let scheduled = yesterday.to_string();
    let id = f.add(
        TASK,
        json!({
            "title":"A repeating task","scheduled":scheduled,
            "repeat":"FREQ=DAILY", "repeat from":"completion", "tags":["project/blue"]
        }),
        "",
    );
    let inbox = json!({"collection":"calternal-tasks.open"});
    let row = f.query(inbox.clone())["rows"][0].clone();
    assert_eq!(row["fields"]["status"], "todo");
    assert_eq!(row["computed"]["overdue"], true);
    assert_eq!(
        row["computed"]["next"],
        yesterday.next_day().unwrap().to_string()
    );
    assert_eq!(row["when"]["done"], true);
    assert_eq!(
        f.query(json!({"from":TASK,"search":"project/blue"}))["rows"][0]["id"],
        id
    );

    let invalid = f
        .call(
            "s.write",
            json!({"changes":[{"op":"change","item":id,"fields":{
                "repeat":"FREQ=WEEKLY"
            }}]}),
            None,
        )
        .unwrap_err();
    assert_eq!(invalid.code, ErrorCode::Conflict);

    let due = yesterday
        .next_day()
        .unwrap()
        .next_day()
        .unwrap()
        .to_string();
    f.write(json!({"op":"perform","item":id,"operation":"schedule","fields":{"scheduled":due}}));
    assert_eq!(f.read(&id)["fields"]["scheduled"], due);
    let done = json!({"op":"perform","item":id,"operation":"done"});
    assert!(
        f.call("s.write", json!({"changes":[done, done]}), None)
            .is_err()
    );
    assert_eq!(f.read(&id)["fields"]["status"], "todo");
    f.call("s.write", json!({"changes":[done]}), None).unwrap();
    assert_eq!(f.query(inbox)["rows"], json!([]));
    let row = f.read(&id);
    assert_eq!(row["fields"]["status"], "done");
    assert_eq!(row["version"], 3);
    let completed = time::OffsetDateTime::parse(
        row["fields"]["completed"].as_str().unwrap(),
        &time::format_description::well_known::Rfc3339,
    )
    .unwrap();
    let next = row["computed"]["next"].as_str().unwrap();
    assert!(
        next.starts_with(&completed.date().next_day().unwrap().to_string()),
        "{next}"
    );
    assert_eq!(row["when"]["done"], false);
    assert_eq!(row["when"]["won't do"], false);
    f.add(TASK, json!({"title":"Another task"}), "");
    let all = f.query(json!({"collection":"calternal-tasks.all","limit":1}));
    assert_eq!(all["totals"], json!([2]));
    assert_eq!(
        all["groups"],
        json!([
            {"key":"done","matched":1,"totals":[1]},
            {"key":"todo","matched":1,"totals":[1]}
        ])
    );
    assert_eq!(all["rows"][0]["groups"], json!(["done"]));
    let result = f.query(json!({"collection":"calternal-tasks.all","search":"Another"}));
    assert_eq!(result["totals"], json!([1]));
}

#[test]
fn installing_a_line_claim_explains_why_it_cannot_run() {
    let f = Fixture::new();
    let bundle = tempfile::tempdir().unwrap();
    std::fs::create_dir(bundle.path().join("kinds")).unwrap();
    std::fs::write(
        bundle.path().join("plugin.md"),
        "---\nplugin: example-lines\nname: Example lines\nversion: 1.0.0\nformat: 1\n---\nExample.\n",
    ).unwrap();
    let spec = include_str!("../../../docs/proposals/kind-and-collection-format-2026-11-24.md");
    let appendix = spec.split_once("### B.2 Tasks").unwrap().1;
    let document = appendix
        .split_once("```markdown\n")
        .unwrap()
        .1
        .split_once("```")
        .unwrap()
        .0;
    let template = include_str!("../../../plugins-v2/calternal-tasks/kinds/tasks.md");
    let claim = document
        .lines()
        .find(|line| line.starts_with("lines:"))
        .unwrap();
    let document = template
        .replace("folder: Tasks", "folder: Example Lines")
        .replace("editable: outside", &format!("editable: outside\n{claim}"));
    std::fs::write(bundle.path().join("kinds/tasks.md"), document).unwrap();
    let error = f
        .host
        .install_local(f.owner, f.space, bundle.path(), false)
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::Forbidden, "{error:?}");
    assert!(error.message.contains("lines in other notes"), "{error:?}");
}

#[test]
fn named_total_failure_is_distinct_from_empty() {
    let f = Fixture::new();
    let directory = f.root.path().join("calculations");
    std::fs::create_dir_all(directory.join("kinds")).unwrap();
    std::fs::create_dir_all(directory.join("collections")).unwrap();
    for (path, source) in [
        (
            "plugin.md",
            "---\nplugin: calculations\nname: Calculations\nversion: 1.0.0\nformat: 1\n---\n",
        ),
        (
            "kinds/entries.md",
            "---\nkind: entries\nname: Entry\nformat: 1\nfolder: Entries\neditable: outside\nfields:\n  title: text, required\n---\nEntry.\n",
        ),
        (
            "collections/totals.md",
            "---\ncollection: totals\ntitle: Totals\nformat: 1\nfrom: entries\ntotals:\n  broken: = 1 / 0\n  quiet: = empty\nviews:\n  list: title\n---\n",
        ),
    ] {
        std::fs::write(directory.join(path), source).unwrap();
    }
    f.host
        .install_local(f.owner, f.space, &directory, false)
        .unwrap();
    let page = f.query(json!({"collection": "calculations.totals"}));
    assert_eq!(page["namedTotals"], json!({"broken": null, "quiet": null}));
    let errors = page["namedTotalErrors"].as_object().unwrap();
    assert_eq!(errors.len(), 1);
    assert!(errors["broken"].is_string());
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
