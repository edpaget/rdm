//! The shared rendering vocabulary: how each block of a view reads as text
//! and as markdown, and how the host asks an extension for one — only for
//! an operation that declares `view`, its failure reported as the
//! extension's and a transport fault making it unavailable.

use std::collections::BTreeMap;

use rdm_host::adapter::Generic;
use rdm_host::semver::{Version, VersionReq};
use rdm_host::view::{Block, NextStep, NoSpell, Spell, TreeItem, View};
use rdm_host::{
    AdapterHints, Error, ErrorClass, Extension, ExtensionError, ExtensionHost, Fault, Host,
    Manifest, OperationSpec, ViewRequest,
};
use rdm_kernel::kind::KindRegistry;
use serde_json::{Value, json};

/// Spells `acme.show {id}` as `acme show <id>`, and nothing else.
struct Acme;

impl Spell for Acme {
    fn spell(&self, op: &str, input: &Value) -> Option<String> {
        (op == "acme.show").then(|| format!("acme show {}", input["id"].as_str().unwrap_or("?")))
    }
}

fn every_block() -> View {
    View::new()
        .heading(1, "Title")
        .fields([("Status", "open"), ("Tags", "a, b")])
        .table(
            vec!["id".to_string(), "title".to_string()],
            vec![
                vec!["a".to_string(), "One | two".to_string()],
                vec!["longer".to_string(), "Line\nbreak".to_string()],
            ],
            None,
        )
        .list(vec!["x".to_string(), "y".to_string()])
        .paragraph("A sentence.")
        .body("Body line one.\n\nBody line two.\n")
        .hint(
            "show it",
            Some(NextStep {
                op: "acme.show".to_string(),
                input: json!({ "id": "a" }),
            }),
        )
}

#[test]
fn every_block_reads_as_text_one_blank_line_apart() {
    assert_eq!(
        every_block().text(&Acme),
        "# Title\n\
         \n\
         Status: open\n\
         Tags: a, b\n\
         \n\
         id      title\n\
         a       One | two\n\
         longer  Line\nbreak\n\
         \n\
         x\n\
         y\n\
         \n\
         A sentence.\n\
         \n\
         Body line one.\n\nBody line two.\n\
         \n\
         Next: acme show a\n"
    );
}

#[test]
fn every_block_reads_as_markdown_cells_escaped() {
    assert_eq!(
        every_block().markdown(&Acme),
        "# Title\n\
         \n\
         - **Status:** open\n\
         - **Tags:** a, b\n\
         \n\
         | id | title |\n\
         | --- | --- |\n\
         | a | One \\| two |\n\
         | longer | Line break |\n\
         \n\
         - x\n\
         - y\n\
         \n\
         A sentence.\n\
         \n\
         Body line one.\n\nBody line two.\n\
         \n\
         > **Next:** `acme show a`\n"
    );
}

#[test]
fn a_hint_the_adapter_cannot_spell_prints_its_text() {
    let view = View::new().hint(
        "list them",
        Some(NextStep {
            op: "acme.list".to_string(),
            input: json!({}),
        }),
    );
    assert_eq!(view.text(&Acme), "Hint: list them\n");
    assert_eq!(view.markdown(&Acme), "> **Hint:** list them\n");
    let unspellable = View::new().hint("anything", None);
    assert_eq!(unspellable.text(&NoSpell), "Hint: anything\n");
    assert_eq!(
        every_block().text(&NoSpell).lines().last(),
        Some("Hint: show it")
    );
}

#[test]
fn an_empty_table_prints_its_empty_text_or_nothing() {
    let empty = |text: Option<&str>| {
        View::new().heading(2, "Tasks").table(
            vec!["id".to_string()],
            Vec::new(),
            text.map(str::to_string),
        )
    };
    assert_eq!(
        empty(Some("No tasks found.")).text(&NoSpell),
        "## Tasks\n\nNo tasks found.\n"
    );
    assert_eq!(
        empty(Some("No tasks found.")).markdown(&NoSpell),
        "## Tasks\n\nNo tasks found.\n"
    );
    assert_eq!(empty(None).text(&NoSpell), "## Tasks\n");
    assert_eq!(View::new().text(&NoSpell), "");
}

#[test]
fn a_view_round_trips_through_json() {
    let view = every_block();
    let encoded = serde_json::to_value(&view).unwrap();
    assert_eq!(
        encoded["blocks"][0],
        json!({ "block": "heading", "level": 1, "text": "Title" })
    );
    assert_eq!(
        encoded["blocks"][1]["fields"][0],
        json!({ "label": "Status", "value": "open" })
    );
    assert_eq!(serde_json::from_value::<View>(encoded).unwrap(), view);
    let decoded: View = serde_json::from_value(json!({
        "blocks": [{ "block": "table", "columns": ["a"], "rows": [] }, { "block": "hint", "text": "t" }]
    }))
    .unwrap();
    assert_eq!(
        decoded.blocks,
        vec![
            Block::Table {
                columns: vec!["a".to_string()],
                rows: Vec::new(),
                empty: None
            },
            Block::Hint {
                text: "t".to_string(),
                next: None,
                label: None
            }
        ]
    );
    let labelled = View::new().hint_labelled(
        "Prev",
        "back",
        Some(NextStep {
            op: "acme.show".to_string(),
            input: json!({ "id": "a" }),
        }),
    );
    let encoded = serde_json::to_value(&labelled).unwrap();
    assert_eq!(encoded["blocks"][0]["label"], json!("Prev"));
    assert_eq!(serde_json::from_value::<View>(encoded).unwrap(), labelled);
    assert!(
        serde_json::to_value(View::new().hint("t", None)).unwrap()["blocks"][0]
            .get("label")
            .is_none(),
        "an unlabelled hint carries no label"
    );
}

#[test]
fn a_quote_reads_as_quoted_lines() {
    let view = View::new()
        .heading(3, "Comment 1")
        .quote("first line\n\nthird line")
        .body("The comment.");
    assert_eq!(
        view.text(&NoSpell),
        "### Comment 1\n\n  > first line\n  >\n  > third line\n\nThe comment.\n"
    );
    assert_eq!(
        view.markdown(&NoSpell),
        "### Comment 1\n\n> first line\n>\n> third line\n\nThe comment.\n"
    );
    // An empty quote prints nothing, and no blank line for it.
    assert_eq!(
        View::new()
            .paragraph("a")
            .quote("")
            .paragraph("b")
            .text(&NoSpell),
        "a\n\nb\n"
    );
    let encoded = serde_json::to_value(View::new().quote("q")).unwrap();
    assert_eq!(
        encoded["blocks"][0],
        json!({ "block": "quote", "text": "q" })
    );
    assert_eq!(
        serde_json::from_value::<View>(encoded).unwrap().blocks,
        vec![Block::Quote {
            text: "q".to_string()
        }]
    );
}

/// A project's roadmaps and their phases, and a task.
fn tree() -> View {
    View::new().heading(1, "demo").tree(vec![
        TreeItem::new("alpha").children(vec![
            TreeItem::new("1 core").note("done"),
            TreeItem::new("2 rest")
                .note("in-progress")
                .children(vec![TreeItem::new("leaf")]),
        ]),
        TreeItem::new("beta"),
        TreeItem::new("fix-bug").note("open"),
    ])
}

#[test]
fn a_tree_reads_as_nested_branches_and_lists() {
    assert_eq!(
        tree().text(&NoSpell),
        "# demo\n\
         \n\
         ├── alpha\n\
         │   ├── 1 core [done]\n\
         │   └── 2 rest [in-progress]\n\
         │       └── leaf\n\
         ├── beta\n\
         └── fix-bug [open]\n"
    );
    assert_eq!(
        tree().markdown(&NoSpell),
        "# demo\n\
         \n\
         - **alpha**\n\
         \x20 - **1 core** `done`\n\
         \x20 - **2 rest** `in-progress`\n\
         \x20   - **leaf**\n\
         - **beta**\n\
         - **fix-bug** `open`\n"
    );
    // An empty tree prints nothing, and no blank line for it.
    assert_eq!(
        View::new()
            .paragraph("a")
            .tree(Vec::new())
            .paragraph("b")
            .text(&NoSpell),
        "a\n\nb\n"
    );
}

#[test]
fn a_tree_round_trips_through_json() {
    let view = tree();
    let encoded = serde_json::to_value(&view).unwrap();
    assert_eq!(encoded["blocks"][1]["block"], json!("tree"));
    assert_eq!(
        encoded["blocks"][1]["items"][2],
        json!({ "text": "fix-bug", "note": "open" }),
        "an item without children or note encodes neither"
    );
    assert_eq!(serde_json::from_value::<View>(encoded).unwrap(), view);
    let decoded: View = serde_json::from_value(json!({
        "blocks": [{ "block": "tree", "items": [{ "text": "a" }] }]
    }))
    .unwrap();
    assert_eq!(
        decoded.blocks,
        vec![Block::Tree {
            items: vec![TreeItem::new("a")]
        }]
    );
}

#[test]
fn a_labelled_hint_names_its_step_with_its_label() {
    let step = || {
        Some(NextStep {
            op: "acme.show".to_string(),
            input: json!({ "id": "a" }),
        })
    };
    let view = View::new()
        .hint_labelled("Prev", "back", step())
        .hint("forward", step());
    assert_eq!(view.text(&Acme), "Prev: acme show a\n\nNext: acme show a\n");
    assert_eq!(
        view.markdown(&Acme),
        "> **Prev:** `acme show a`\n\n> **Next:** `acme show a`\n"
    );
    let unspellable = View::new().hint_labelled("Prev", "back", None);
    assert_eq!(unspellable.text(&Acme), "Hint: back\n");
    assert_eq!(unspellable.markdown(&Acme), "> **Hint:** back\n");
}

#[test]
fn the_generic_rendering_is_a_view() {
    let table = Generic::from_output(&json!({}), &json!([{ "id": "a", "n": 1 }, { "id": "bb" }]));
    assert_eq!(
        table.view(),
        View::new().table(
            vec!["id".to_string(), "n".to_string()],
            vec![
                vec!["a".to_string(), "1".to_string()],
                vec!["bb".to_string(), String::new()]
            ],
            None
        )
    );
    assert_eq!(table.human(), "id  n\na   1\nbb\n");
    let record = Generic::from_output(&json!({}), &json!({ "id": "n1" }));
    assert_eq!(record.view(), View::new().fields([("id", "n1")]));
    assert_eq!(record.markdown(), "- **id:** n1\n");
    assert_eq!(Generic::Empty.view(), View::new().paragraph("(none)"));
}

/// An extension `acme` whose `acme.card` declares `view` and whose
/// `acme.plain` does not; its view fails for an output without an `id`,
/// and faults when the output asks it to.
struct Viewing {
    asked: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    fault: Option<Fault>,
    implemented: bool,
}

impl Extension for Viewing {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        let op = |name: &str, view: bool| OperationSpec {
            name: name.to_string(),
            summary: name.to_string(),
            input: json!({ "type": "object" }),
            output: json!({}),
            mutates: false,
            hints: AdapterHints::default(),
            renders: Vec::new(),
            view,
        };
        Ok(Manifest {
            name: "acme".to_string(),
            version: Version::new(1, 0, 0),
            api: VersionReq::parse("^0.1.7").unwrap(),
            requires: BTreeMap::new(),
            operations: vec![op("acme.card", true), op("acme.plain", false)],
            subscriptions: Vec::new(),
            routes: Vec::new(),
            assets: Vec::new(),
            slots: Vec::new(),
            fields: Vec::new(),
        })
    }

    fn call(&mut self, _: &str, _: Value, _: &mut dyn Host) -> Result<Value, ExtensionError> {
        Ok(json!({}))
    }

    fn view(&mut self, request: &ViewRequest<'_>) -> Result<View, ExtensionError> {
        if !self.implemented {
            return Err(ExtensionError::new(
                "host.view-not-handled",
                "default",
                ErrorClass::Internal,
            ));
        }
        self.asked.lock().unwrap().push(request.op.to_string());
        if request.output["crash"] == json!(true) {
            self.fault = Some(Fault::Crashed {
                message: "gone".to_string(),
            });
        }
        match request.output["id"].as_str() {
            Some(id) => Ok(View::new().heading(2, format!("Card {id}"))),
            None => Err(ExtensionError::new(
                "acme.no-id",
                "a card needs an id",
                ErrorClass::InvalidInput,
            )),
        }
    }

    fn take_fault(&mut self) -> Option<Fault> {
        self.fault.take()
    }
}

fn host_with(kinds: &KindRegistry, extension: Box<dyn Extension>) -> ExtensionHost<'_> {
    let host = ExtensionHost::builder(kinds).extension(extension).build();
    assert!(host.refusals().is_empty(), "{:?}", host.refusals());
    host
}

#[test]
fn the_host_asks_for_a_view_only_when_the_operation_declares_one() {
    let kinds = KindRegistry::new();
    let asked = std::sync::Arc::default();
    let mut host = host_with(
        &kinds,
        Box::new(Viewing {
            asked: std::sync::Arc::clone(&asked),
            fault: None,
            implemented: true,
        }),
    );
    assert_eq!(
        host.view("acme.card", &json!({ "id": "c1" })).unwrap(),
        Some(View::new().heading(2, "Card c1"))
    );
    assert_eq!(
        host.view("acme.plain", &json!({ "id": "c1" })).unwrap(),
        None
    );
    assert_eq!(*asked.lock().unwrap(), ["acme.card"]);

    match host.view("acme.card", &json!({})).unwrap_err() {
        Error::Extension {
            extension, error, ..
        } => {
            assert_eq!(extension, "acme");
            assert_eq!(error.code, "acme.no-id");
        }
        other => panic!("expected the extension's error, got {other:?}"),
    }
    // A failed view leaves the extension available; a fault does not.
    assert!(
        host.view("acme.card", &json!({ "id": "c2" }))
            .unwrap()
            .is_some()
    );
    assert!(matches!(
        host.view("acme.card", &json!({ "id": "c3", "crash": true })),
        Err(Error::ExtensionCrashed { .. })
    ));
    assert!(matches!(
        host.view("acme.card", &json!({ "id": "c4" })),
        Err(Error::ExtensionUnavailable { .. })
    ));
    assert!(matches!(
        host.view("acme.nope", &json!({})),
        Err(Error::UnknownOperation { .. })
    ));
}

/// An extension that declares `view` and keeps the default
/// `Extension::view`.
struct Undescribed;

impl Extension for Undescribed {
    fn manifest(&mut self) -> Result<Manifest, ExtensionError> {
        Viewing {
            asked: std::sync::Arc::default(),
            fault: None,
            implemented: false,
        }
        .manifest()
    }

    fn call(&mut self, _: &str, _: Value, _: &mut dyn Host) -> Result<Value, ExtensionError> {
        Ok(json!({}))
    }
}

#[test]
fn the_default_view_is_not_handled() {
    let kinds = KindRegistry::new();
    let mut host = host_with(&kinds, Box::new(Undescribed));
    match host.view("acme.card", &json!({ "id": "c1" })).unwrap_err() {
        Error::Extension { error, .. } => {
            assert_eq!(error.code, "host.view-not-handled");
            assert!(error.message.contains("Extension::view"), "{error}");
        }
        other => panic!("expected the extension's error, got {other:?}"),
    }
}
