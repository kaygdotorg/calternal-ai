//! Conformance examples for the shipped format and specification.
use super::*;

fn blocks(source: &str) -> impl Iterator<Item = &str> {
    source
        .split("```")
        .skip(1)
        .step_by(2)
        .filter_map(|block| block.strip_prefix("markdown\n"))
}

#[test]
fn reading_list_and_appendix_b() {
    // Revision 11's proposal examples can lead the parser. Exercise the
    // Reading List bundle people can install with this release.
    let files = [
        PluginFile {
            path: "plugin.md",
            text: Some(include_str!(
                "../../../../plugins-v2/calternal-reading-list/plugin.md"
            )),
        },
        PluginFile {
            path: "kinds/reading.md",
            text: Some(include_str!(
                "../../../../plugins-v2/calternal-reading-list/kinds/reading.md"
            )),
        },
        PluginFile {
            path: "collections/unread.md",
            text: Some(include_str!(
                "../../../../plugins-v2/calternal-reading-list/collections/unread.md"
            )),
        },
        PluginFile {
            path: "collections/all.md",
            text: Some(include_str!(
                "../../../../plugins-v2/calternal-reading-list/collections/all.md"
            )),
        },
    ];
    let plugin = parse_plugin(
        &files,
        &InstallOptions {
            official: OFFICIAL,
            ..InstallOptions::default()
        },
    )
    .unwrap();
    let kind = &plugin.kinds["reading"];
    let item = parse_item("---\ntitle: Saved\nurl: https://example.test/link\n---\n").unwrap();
    let metadata = Fields::new();
    let row = Row {
        fields: item.fields(),
        metadata: &metadata,
    };
    let result = evaluate_query(
        &plugin.collections["unread"],
        kind,
        &[row],
        Page::default(),
        &EvalContext::default(),
    )
    .unwrap();
    assert_eq!(result.rows.len(), 1);
    let changes = apply_operation(
        kind,
        "mark read",
        &OperationInput {
            item: Some(row),
            fields: &metadata,
            record: None,
        },
        &EvalContext::default(),
    )
    .unwrap();
    assert!(
        matches!(changes.as_slice(), [Change::Update(fields)] if fields["read"] == Value::Bool(true))
    );

    let appendix = SPEC
        .split_once("## Appendix B. The four kinds rewritten")
        .unwrap()
        .1
        .split_once("## Appendix C.")
        .unwrap()
        .0;
    let manifest =
        "---\nplugin: example\nname: Example\nversion: 1.0.0\nformat: 1\n---\nExample.\n";
    let mut count = 0;
    for document in blocks(appendix).filter(|block| block.starts_with("---\nkind: ")) {
        let id = document
            .lines()
            .nth(1)
            .unwrap()
            .strip_prefix("kind: ")
            .unwrap();
        let path = format!("kinds/{id}.md");
        let files = [
            PluginFile {
                path: "plugin.md",
                text: Some(manifest),
            },
            PluginFile {
                path: "operations.ts",
                text: None,
            },
            PluginFile {
                path: &path,
                text: Some(document),
            },
        ];
        let compiled = parse_plugin(&files, &InstallOptions::default())
            .unwrap_or_else(|error| panic!("{id}: {error}"));
        let kind = &compiled.kinds[id];
        if id == "events" {
            assert_eq!(kind.line_claim.as_ref().unwrap().targets, ["days"]);
            assert_eq!(kind.dav[0].properties.len(), 8);
            let lines =
                calternal_format::scan_note_lines("23:30 - 01:00 Late session\nall day Away")
                    .unwrap();
            let claim = kind.line_claim.as_ref().unwrap();
            let timed = claim.time_fields(&lines[0].item, "2026-11-27").unwrap();
            assert_eq!(timed["end"], Value::Time("2026-11-28T01:00:00".into()));
            let all_day = claim.time_fields(&lines[1].item, "2026-11-27").unwrap();
            assert_eq!(all_day["start"], Value::Date("2026-11-27".into()));
        }
        if id == "tasks" {
            let claim = kind.line_claim.as_ref().unwrap();
            assert_eq!(
                claim.targets,
                ["calternal-notes.notes", "calternal-calendar.days"]
            );
            assert_eq!(
                claim.checkbox.as_ref().unwrap().value('X'),
                Some(&Value::Text("done".into()))
            );
        }
        count += 1;
    }
    assert_eq!(count, 3);
}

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
    let collections = ["today", "week", "all-tasks"].map(|id| (
        format!("collections/{id}.md"),
        format!("---\ncollection: {id}\ntitle: Test\nformat: 1\nfrom: files\nviews:\n  list: name\n---\n"),
    ));
    files.extend(collections.iter().map(|(path, text)| PluginFile {
        path,
        text: Some(text),
    }));
    let plugin = parse_plugin(&files, &InstallOptions::default()).unwrap();
    assert_eq!(plugin.kinds["reading"].fields.len(), 1);
    assert_eq!(plugin.sidebars["tasks"].entries.len(), 6);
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
