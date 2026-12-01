//! Executable examples and semantic checks from the format proposal.

use super::*;

#[test]
fn appendix_item_and_link_comparisons() {
    let item =
        parse_item("---\ncalternal-reading-list: yes\ncalternal-reading-list.saved: true\n---\n")
            .unwrap();
    assert_eq!(
        item.fields()["calternal-reading-list.saved"],
        Value::Bool(true)
    );
    assert_eq!(
        item.fields()["calternal-reading-list"],
        Value::Text("yes".into())
    );
    let fields = Fields::new();
    let metadata = Fields::from([("id".into(), Value::Text("project".into()))]);
    let row = Row {
        fields: &fields,
        metadata: &metadata,
    };
    let context = EvalContext {
        open_item: Some(row),
        outgoing_links: &["project"],
        ..EvalContext::default()
    };
    assert_eq!(
        evaluate(
            &parse_expression("links to open item").unwrap(),
            row,
            &context
        )
        .unwrap(),
        Value::Bool(true)
    );
    assert!(parse_expression("project.owner.name").is_err());
}

#[test]
fn refusal_uses_only_the_installed_operation_schema() {
    let original = CHAT[1].text.unwrap();
    let changed = original.replace(
        "      text: long text, required",
        "      body: long text, required",
    );
    let mut chat_files = CHAT.to_vec();
    chat_files[1].text = Some(&changed);
    let manifest = CHAT[0]
        .text
        .unwrap()
        .replace("gives text text", "gives text body")
        .replace("inputs chats.send", "inputs send");
    chat_files[0].text = Some(&manifest);
    let chat = parse_plugin(
        &chat_files,
        &InstallOptions {
            official: OFFICIAL,
            ..InstallOptions::default()
        },
    )
    .unwrap();
    assert_eq!(
        chat.manifest.slots["composer"].input_operation.as_deref(),
        Some("send")
    );
    let installed = [chat];
    let options = InstallOptions {
        installed: &installed,
        ..InstallOptions::default()
    };
    let manifest = "---\nplugin: filters\nname: Filters\nformat: 1\nversion: 1.0.0\nrefuses:\n  [calternal-chat.send]:\n    contains(body, \"test\"), \"Please choose a different message\"\n---\nProvides a message rule.\n";
    let parsed = parse_plugin(
        &[PluginFile {
            path: "plugin.md",
            text: Some(manifest),
        }],
        &options,
    )
    .unwrap();
    assert_eq!(parsed.manifest.refusals.len(), 1);
    assert!(!parsed.description_only);
    let bad = manifest.replace("contains(body", "contains(state.draft");
    let error = parse_plugin(
        &[PluginFile {
            path: "plugin.md",
            text: Some(&bad),
        }],
        &options,
    )
    .unwrap_err();
    assert_eq!((error.path.as_deref(), error.line), (Some("plugin.md"), 8));
}

#[test]
fn viewer_fields_cannot_enter_shared_search() {
    let original = CHAT[1].text.unwrap();
    let original = original.replace("records:\n", "  badge: = unread > 0\nrecords:\n");
    let mut files = CHAT.to_vec();
    files[1].text = Some(&original);
    let options = InstallOptions {
        official: OFFICIAL,
        ..InstallOptions::default()
    };
    let plugin = parse_plugin(&files, &options).unwrap();
    let kind = &plugin.kinds["chats"];
    assert!(kind.fields["badge"].is_per_viewer());
    assert!(!kind.fields["title"].is_per_viewer());
    let invalid = original.replace(
        "row: title title, leading people, unread",
        "row: title title, leading people, unread\nsearch: badge",
    );
    files[1].text = Some(&invalid);
    let error = parse_plugin(&files, &options).unwrap_err();
    assert!(error.message.contains("shared search index"));
}

#[test]
fn formulas_use_exact_values_and_explicit_time() {
    let fields = Fields::from([("rule".into(), Value::Text("FREQ=WEEKLY;BYDAY=MO".into()))]);
    let metadata = Fields::new();
    let row = Row {
        fields: &fields,
        metadata: &metadata,
    };
    let context = EvalContext {
        today: Some("2026-11-27"),
        ..EvalContext::default()
    };
    for (formula, expected) in [
        ("0.1 + 0.2", Value::Number("0.3".parse().unwrap())),
        ("first(empty, 1.25)", Value::Number("1.25".parse().unwrap())),
        (
            "next(rule, after: today())",
            Value::Date("2026-11-30".into()),
        ),
        ("date(today() + 1mo)", Value::Date("2026-12-27".into())),
    ] {
        assert_eq!(
            evaluate(&parse_expression(formula).unwrap(), row, &context).unwrap(),
            expected
        );
    }
    let invalid = parse_expression("10 EUR + 10 USD").unwrap();
    assert!(
        evaluate(&invalid, row, &context)
            .unwrap_err()
            .message
            .contains("same currency")
    );
}

#[test]
fn remaining_standalone_specification_examples() {
    let document = |start: &str| {
        blocks(SPEC)
            .find(|block| block.starts_with(start))
            .unwrap_or_else(|| panic!("Missing example starting with {start}"))
    };
    let manifest =
        "---\nplugin: example\nname: Example\nversion: 1.0.0\nformat: 1\n---\nExample.\n";
    let mut files = vec![
        PluginFile {
            path: "plugin.md",
            text: Some(manifest),
        },
        PluginFile {
            path: "kinds/reading.md",
            text: Some(document("---\nkind: reading")),
        },
        PluginFile {
            path: "sidebars/tasks.md",
            text: Some(document("---\nsidebar: tasks")),
        },
    ];
    files.extend([
        PluginFile {
            path: "kinds/calendars.md",
            text: Some("---\nkind: calendars\nname: Calendar\nformat: 1\nfolder: Calendars\neditable: outside\nfields:\n  account: text\n---\nCalendar sources.\n"),
        },
        PluginFile {
            path: "kinds/tasks.md",
            text: Some("---\nkind: tasks\nname: Task\nformat: 1\nfolder: Tasks\neditable: outside\nfields:\n  calendar: link(calendars)\n  tags: tags\n---\nTasks for the sidebar.\n"),
        },
    ]);
    let collections = ["today", "week", "all-tasks"].map(|id| (
        format!("collections/{id}.md"),
        format!("---\ncollection: {id}\ntitle: Test\nformat: 1\nfrom: tasks\nviews:\n  list: calendar\n---\n"),
    ));
    files.extend(collections.iter().map(|(path, text)| PluginFile {
        path,
        text: Some(text),
    }));
    let plugin = parse_plugin(&files, &InstallOptions::default()).unwrap();
    assert_eq!(plugin.kinds["reading"].fields.len(), 1);
    let sidebar = &plugin.sidebars["tasks"];
    assert_eq!(sidebar.entries.len(), 6);
    let calendar = sidebar.entries[2].dynamic.as_ref().unwrap();
    assert_eq!(calendar.kind, "calendars");
    assert_eq!(calendar.link.as_deref(), Some("calendar"));
    assert!(calendar.condition.is_some());
    let tags = sidebar.entries[3].dynamic.as_ref().unwrap();
    assert!(tags.tags);
    assert_eq!(tags.kind, "tasks");
    let item = parse_item(document("---\ntitle: How Discord")).unwrap();
    assert_eq!(item.fields()["read"], Value::Bool(false));
    let agents = parse_agent_rules(document("---\nrules: agents")).unwrap();
    assert_eq!(agents.rules.len(), 4);
}

#[test]
fn calendar_and_expanding_collections_share_the_window_engine() {
    use calternal_format::{
        CalendarSeries, OccurrenceOverride, expand_calendar_window, parse_repeat,
    };
    let manifest =
        "---\nplugin: calendar\nname: Calendar\nformat: 1\nversion: 1.0.0\n---\nEvents.\n";
    let kind = "---\nkind: entries\nname: Entry\nformat: 1\nfolder: Entries\neditable: outside\nfields:\n  start: when\n  repeat: repeat\n---\nEntries.\n";
    let rule = parse_repeat("FREQ=WEEKLY;BYDAY=MO,TH,FR").unwrap();
    let override_slot = [OccurrenceOverride {
        original: "2026-11-23",
        start: "2026-11-26",
    }];
    let input = [
        CalendarSeries {
            index: 2,
            start: "2026-11-23",
            rule: Some(&rule),
            exclusions: &["2026-11-27"],
            overrides: &override_slot,
        },
        CalendarSeries {
            index: 9,
            start: "2026-11-25T11:00:00",
            rule: None,
            exclusions: &[],
            overrides: &[],
        },
    ];
    for view in [
        "views:\n  calendar: start\n",
        "expand: repeat\nviews:\n  list: start\n",
    ] {
        let collection = format!(
            "---\ncollection: entries\ntitle: Entries\nformat: 1\nfrom: entries\n{view}---\n"
        );
        let plugin = parse_plugin(
            &[
                PluginFile {
                    path: "plugin.md",
                    text: Some(manifest),
                },
                PluginFile {
                    path: "kinds/entries.md",
                    text: Some(kind),
                },
                PluginFile {
                    path: "collections/entries.md",
                    text: Some(&collection),
                },
            ],
            &InstallOptions::default(),
        )
        .unwrap();
        let occurrences = expand_calendar_window(
            &plugin.collections["entries"],
            &input,
            "2026-11-24",
            "2026-11-28",
        )
        .unwrap();
        assert_eq!(
            occurrences
                .iter()
                .map(|slot| slot.index)
                .collect::<Vec<_>>(),
            [9, 2, 2]
        );
        assert_eq!(
            occurrences[1].occurrence.original,
            Value::Date("2026-11-23".into())
        );
    }
}

#[test]
fn contacts_mapping_and_duplicate_line_claims_are_checked() {
    let manifest =
        "---\nplugin: example\nname: Example\nformat: 1\nversion: 1.0.0\n---\nExample.\n";
    let contact = concat!(
        "---\nkind: contacts\nname: Contact\nformat: 1\nfolder: Contacts\neditable: outside\n",
        "fields:\n  title: text, required\n  email: text\n  note: long text\n",
        "vcard:\n  title: FN\n  email: EMAIL\n  note: NOTE\n---\nContacts.\n",
    );
    let files = [
        PluginFile {
            path: "plugin.md",
            text: Some(manifest),
        },
        PluginFile {
            path: "kinds/contacts.md",
            text: Some(contact),
        },
    ];
    let contacts = parse_plugin(&files, &InstallOptions::default()).unwrap();
    assert_eq!(
        contacts.kinds["contacts"].dav[0].component,
        calternal_format::DavComponent::Card
    );
    let unsafe_contact = contact.replace("email: EMAIL", "email: URL");
    let mut invalid = files;
    invalid[1].text = Some(&unsafe_contact);
    assert!(parse_plugin(&invalid, &InstallOptions::default()).is_err());

    let checkboxes = concat!(
        "---\nkind: entries\nname: Entry\nformat: 1\nfolder: Entries\neditable: outside\n",
        "lines: checkbox in [notes.pages]\nfields:\n  done: yes/no\n---\nEntries.\n",
    );
    let other = checkboxes
        .replace("kind: entries", "kind: other")
        .replace("folder: Entries", "folder: Other");
    let files = [
        files[0],
        PluginFile {
            path: "kinds/entries.md",
            text: Some(checkboxes),
        },
        PluginFile {
            path: "kinds/other.md",
            text: Some(&other),
        },
    ];
    let error = parse_plugin(&files, &InstallOptions::default()).unwrap_err();
    assert!(error.message.contains("same line form"));
}
