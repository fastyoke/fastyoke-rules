// SPDX-FileCopyrightText: 2026 FastYoke, Inc.
// SPDX-License-Identifier: Apache-2.0

//! Crate tests: one positive and one negative case per rule family over
//! hand-built documents, the profile matrix, deterministic ordering, the
//! report's serde round-trip, and the language corpus and the shipped
//! sources as smoke inputs (every document lints without panicking).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use serde_json::{json, Value};

use crate::{
    from_compiled, from_schema_json, idempotency_forms_key, lint, lint_compiled, Profile, Report,
    Severity,
};

#[cfg(fastyoke_monorepo)]
const LANG_CORPUS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../fastyoke-lang/corpus");
#[cfg(fastyoke_monorepo)]
const SHIPPED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../backend/assets/yokes");

#[cfg(fastyoke_monorepo)]
fn snapshots(dir: &str) -> Vec<(String, Value)> {
    fn walk(dir: &std::path::Path, out: &mut Vec<(String, Value)>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.filter_map(Result::ok) {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, out);
            } else if path.to_string_lossy().ends_with(".yoke.json") {
                let text = std::fs::read_to_string(&path).unwrap();
                out.push((
                    path.to_string_lossy().into_owned(),
                    serde_json::from_str(&text).unwrap(),
                ));
            }
        }
    }
    let mut out = Vec::new();
    walk(std::path::Path::new(dir), &mut out);
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn ids(report: &Report) -> Vec<&str> {
    report.findings.iter().map(|f| f.rule.as_str()).collect()
}

fn has(report: &Report, rule: &str) -> bool {
    ids(report).contains(&rule)
}

/// A minimal valid document, to mutate per test.
fn minimal() -> Value {
    json!({
        "meta": { "slug": "tickets", "name": "Tickets", "tagline": "A queue.", "category": "Ops",
                  "industries": [], "icon": "ticket", "classification": "pure_declarative",
                  "authors": [], "version": 1, "spec_version": "1.0" },
        "branding": { "primary": "#4f46e5", "accent": null, "mode": "light" },
        "tier": { "kind": "free" },
        "boards": [{
            "entity_name": "Ticket",
            "ui_aliases": { "singular": "Ticket", "plural": "Tickets" },
            "states": [{ "name": "Open", "is_initial": true }, { "name": "Closed", "is_initial": false }],
            "transitions": [{ "event": "close", "from": "Open", "to": "Closed", "guard": null }],
            "terminal_states": ["Closed"]
        }],
        "pages": [], "bridges": [], "seed": null, "extensions": [], "engine": null
    })
}

#[test]
fn a_workflow_with_no_retry_key_suggests_one_and_a_named_key_is_quiet() {
    for profile in Profile::ALL {
        let report = lint_compiled(&minimal(), *profile);
        if *profile == Profile::Clinical {
            assert!(
                report.findings.is_empty(),
                "{profile:?}: {:?}",
                ids(&report)
            );
            continue;
        }
        assert_eq!(ids(&report), vec!["fsm/idempotency-omitted"], "{profile:?}");
        let found = &report.findings[0];
        assert_eq!(found.severity, Severity::Info);
        assert_eq!(
            found.suggestion.as_ref().unwrap().ops,
            vec![json!({
                "op": "set_idempotency",
                "board": "Ticket",
                "parts": ["job", "event", "client_key"]
            })]
        );
    }
    let mut named = minimal();
    named["boards"][0]["idempotency"] = json!({ "parts": ["job", "event", "client_key"] });
    for profile in Profile::ALL {
        let report = lint_compiled(&named, *profile);
        assert!(
            report.findings.is_empty(),
            "{profile:?}: {:?}",
            ids(&report)
        );
    }
    let mut narrower = minimal();
    narrower["boards"][0]["idempotency"] = json!({ "parts": ["job"] });
    assert!(!has(
        &lint_compiled(&narrower, Profile::Tenant),
        "fsm/idempotency-omitted"
    ));
    let mut over = minimal();
    over["boards"][0]["transitions"][0]["idempotency"] = json!({ "parts": ["job", "event"] });
    assert!(has(
        &lint_compiled(&over, Profile::Tenant),
        "fsm/idempotency-omitted"
    ));
}

#[test]
fn fsm_rules_fire_on_their_shapes() {
    let mut doc = minimal();
    let board = &mut doc["boards"][0];
    board["states"] = json!([
        { "name": "Open", "is_initial": true }, { "name": "Cancelled", "is_initial": false },
        { "name": "in_review", "is_initial": false }, { "name": "Lost", "is_initial": false },
        { "name": "Island", "is_initial": false }
    ]);
    board["transitions"] = json!([
        { "event": "cancel", "from": "Open", "to": "Cancelled", "guard": null },
        { "event": "cancel", "from": "Open", "to": "Nowhere", "guard": null },
        { "event": "Loop", "from": "Open", "to": "Open", "guard": null },
        { "event": "bad", "from": "Open", "to": "in_review", "guard": { "kind": "json_logic", "frobnicate": [1] } },
        { "event": "back", "from": "Lost", "to": "Open", "guard": null }
    ]);
    board["terminal_states"] = json!(["Cancelled", "Lost"]);
    let report = lint_compiled(&doc, Profile::Tenant);
    for rule in [
        "fsm/cancelled-state",
        "fsm/non-pascal-state",
        "fsm/unknown-state",
        "fsm/orphan-state",
        "fsm/unreachable-state",
        "fsm/duplicate-transition",
        "fsm/terminal-has-exit",
        "fsm/dead-end-state",
        "fsm/malformed-guard",
        "fsm/unbounded-self-loop",
        "fsm/event-not-verb",
    ] {
        assert!(has(&report, rule), "{rule} missing from {:?}", ids(&report));
    }
    assert!(!has(&report, "fsm/no-terminal"));
    assert!(!has(&report, "fsm/initial-state-count"));

    let mut doc = minimal();
    doc["boards"][0]["states"][1]["is_initial"] = json!(true);
    doc["boards"][0]["terminal_states"] = json!([]);
    let report = lint_compiled(&doc, Profile::Tenant);
    assert!(has(&report, "fsm/initial-state-count"));
    assert!(has(&report, "fsm/no-terminal"));

    let mut doc = minimal();
    let states: Vec<Value> = (0..51)
        .map(|i| json!({ "name": format!("S{i}"), "is_initial": i == 0 }))
        .collect();
    doc["boards"][0]["states"] = Value::Array(states);
    assert!(has(
        &lint_compiled(&doc, Profile::Tenant),
        "fsm/too-many-states"
    ));
}

#[test]
fn a_self_loop_with_actions_is_an_error_and_a_guarded_one_is_clean() {
    let mut doc = minimal();
    doc["boards"][0]["transitions"] = json!([
        { "event": "touch", "from": "Open", "to": "Open", "guard": null,
          "actions": [{ "action_type": "WEBHOOK", "payload_template": {} }] },
        { "event": "close", "from": "Open", "to": "Closed", "guard": null }
    ]);
    let report = lint_compiled(&doc, Profile::Tenant);
    let f = report
        .findings
        .iter()
        .find(|f| f.rule == "fsm/unbounded-self-loop")
        .unwrap();
    assert_eq!(f.severity, Severity::Error);

    doc["boards"][0]["transitions"][0]["guard"] =
        json!({ "kind": "json_logic", "<": [{ "var": "n" }, 3] });
    assert!(!has(
        &lint_compiled(&doc, Profile::Tenant),
        "fsm/unbounded-self-loop"
    ));
}

#[test]
fn a_related_guard_is_well_formed_and_a_bad_operator_is_not() {
    let mut doc = minimal();
    doc["boards"][0]["transitions"][0]["guard"] = json!({
        "kind": "related_count", "entity": "Note", "op": ">=", "n": 2,
        "where": { "BinOp": ["Eq", { "Col": { "source": 0, "path": { "TopLevel": "ticket" } } }, { "Param": "this" }] }
    });
    assert!(!has(
        &lint_compiled(&doc, Profile::Tenant),
        "fsm/malformed-guard"
    ));
    doc["boards"][0]["transitions"][0]["guard"]["op"] = json!("~");
    assert!(has(
        &lint_compiled(&doc, Profile::Tenant),
        "fsm/malformed-guard"
    ));
}

#[test]
fn a_related_all_guard_is_well_formed_and_a_bad_clause_is_not() {
    let mut doc = minimal();
    let clause = json!({ "label": "Two notes", "agg": "count", "source": { "entity": "Note" },
        "where": null, "op": ">=", "n": 2 });
    doc["boards"][0]["transitions"][0]["guard"] =
        json!({ "kind": "related_all", "clauses": [clause.clone()] });
    assert!(!has(
        &lint_compiled(&doc, Profile::Tenant),
        "fsm/malformed-guard"
    ));
    for bad in [
        json!({ "kind": "related_all", "clauses": [] }),
        json!({ "kind": "related_all", "clauses": [{ "label": "", "op": ">=", "n": 1 }] }),
        json!({ "kind": "related_all", "clauses": [{ "label": "x", "op": "~", "n": 1 }] }),
        json!({ "kind": "related_all", "clauses": vec![clause.clone(); 9] }),
    ] {
        doc["boards"][0]["transitions"][0]["guard"] = bad.clone();
        assert!(
            has(&lint_compiled(&doc, Profile::Tenant), "fsm/malformed-guard"),
            "{bad}"
        );
    }
}

#[test]
fn a_related_all_value_in_a_browser_position_is_flagged() {
    let mut doc = minimal();
    doc["pages"] = json!([{ "slug": "home", "kind": "list_page", "entity_name": null, "blocks": [
        { "id": "a", "type": "action_button", "config": { "label": "Go", "visible_when": { "kind": "related_all", "clauses": [] } } }
    ]}]);
    assert!(has(
        &lint_compiled(&doc, Profile::Tenant),
        "effect/set-expression-in-browser-position"
    ));
}

#[test]
fn schema_dialects_are_normalized_and_noted() {
    let schema = json!({
        "initial": "draft",
        "states": { "draft": { "name": "draft" }, "done": { "name": "done", "sla": { "threshold_secs": 0 } } },
        "transitions": [{ "event": "finish", "from": "draft", "to": "done" }],
        "terminal_states": ["done"]
    });
    let input = from_schema_json(&schema);
    assert_eq!(input.dialect.len(), 2, "initial and event were translated");
    let report = lint(&input, Profile::Schema);
    assert!(has(&report, "fsm/dialect-mismatch"));
    assert!(has(&report, "fsm/sla-malformed"), "{:?}", ids(&report));
    assert!(has(&report, "fsm/non-pascal-state"));
    assert!(
        report.findings.iter().all(|f| f.rule.starts_with("fsm/")),
        "the schema profile runs fsm/* only: {:?}",
        ids(&report)
    );
}

#[test]
fn page_rules_fire_on_their_shapes() {
    let mut doc = minimal();
    doc["pages"] = json!([
        { "slug": "home", "kind": "list_page", "entity_name": null, "blocks": [
            { "id": "h1", "type": "heading", "config": { "text": "Tickets" } },
            { "id": "p1", "type": "paragraph", "config": { "text": "A queue." } },
            { "id": "b1", "type": "entity_related_list", "config": { "related_entity_name": "Note" } },
            { "id": "b2", "type": "no_such_block", "config": {} },
            { "id": "b3", "type": "job_list", "config": { "schema_id": "" } }
        ]},
        { "slug": "t1", "kind": "detail_template", "entity_name": "Ticket", "blocks": [] },
        { "slug": "t2", "kind": "detail_template", "entity_name": "Ticket", "blocks": [{ "id": "x", "type": "section", "config": {} }] },
        { "slug": "c", "kind": "custom", "entity_name": null, "blocks": [] },
        { "slug": "s", "kind": "spa", "entity_name": null, "blocks": [], "spa_dir": "s/",
          "spa_files": { "s/App.tsx": "", "s/styles.css": "", "other/x.tsx": "" } }
    ]);
    doc["navigation"] = json!(["home", "t1"]);
    let report = lint_compiled(&doc, Profile::Tenant);
    for rule in [
        "page/custom-page-extension",
        "page/detail-template-in-nav",
        "page/one-template-per-entity",
        "page/block-placement",
        "page/unknown-block-type",
        "page/title-block-in-layout",
        "page/empty-page",
        "page/job-list-unresolved",
        "page/spa-entry",
        "page/spa-unsupported-file",
        "page/spa-without-grant",
    ] {
        assert!(has(&report, rule), "{rule} missing from {:?}", ids(&report));
    }
    assert_eq!(
        report
            .findings
            .iter()
            .filter(|f| f.rule == "page/spa-unsupported-file")
            .count(),
        2,
        "the stylesheet and the file outside the directory"
    );
    assert!(
        !has(&report, "page/entity-without-page"),
        "the detail template renders Ticket"
    );
}

#[test]
fn a_card_grid_template_holds_detail_blocks_on_a_list_page() {
    // The card template renders per record (detail vocabulary), so a related
    // list inside it is fine on a list page; the same block outside a card
    // grid's template is still refused, and a list-only block inside one is.
    let mut doc = minimal();
    doc["pages"] = json!([{ "slug": "home", "kind": "list_page", "entity_name": null, "blocks": [
        { "id": "cg", "type": "card_grid", "config": {
            "source": { "kind": "entity", "entity_name": "Ticket" },
            "header": { "title_field": "title" },
            "template": {
                "body": [ { "id": "f", "type": "entity_field", "config": { "field_key": "title" } } ],
                "related": [ { "id": "r", "type": "entity_related_list", "config": { "related_entity_name": "Note" } } ]
            },
            "actions": [ { "id": "a", "type": "action_button", "config": { "label": "Go" } } ]
        } }
    ]}]);
    let report = lint_compiled(&doc, Profile::Tenant);
    let placement: Vec<&str> = report
        .findings
        .iter()
        .filter(|f| f.rule == "page/block-placement")
        .map(|f| f.path.as_str())
        .collect();
    assert!(
        placement.is_empty(),
        "card template blocks flagged: {placement:?}"
    );

    doc["pages"][0]["blocks"][0]["config"]["template"]["body"] =
        json!([ { "id": "jl", "type": "job_list", "config": { "schema_id": "" } } ]);
    doc["pages"][0]["blocks"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "id": "loose", "type": "entity_related_list", "config": {} }));
    let report = lint_compiled(&doc, Profile::Tenant);
    let placement: Vec<&str> = report
        .findings
        .iter()
        .filter(|f| f.rule == "page/block-placement")
        .map(|f| f.path.as_str())
        .collect();
    assert_eq!(placement.len(), 2, "{placement:?}");
    assert!(
        placement
            .iter()
            .any(|p| p.contains("/config/template/body/0")),
        "{placement:?}"
    );
    assert!(
        placement.iter().any(|p| p.ends_with("/blocks/1")),
        "{placement:?}"
    );
}

#[test]
fn seed_rules_fire_on_their_shapes() {
    let mut doc = minimal();
    doc["seed"] = json!({
        "class": "demo",
        "entities": { "Ticket": [{ "id": "t-1", "title": "A" }] },
        "jobs": [
            { "id": "j-1", "schema_name": "Ticket", "current_state": "Closed", "context_record_id": "t-1" },
            { "id": "j-2", "schema_name": "Ticket", "current_state": "Closed", "context_record_id": "t-9" }
        ]
    });
    let report = lint_compiled(&doc, Profile::Tenant);
    assert!(
        has(&report, "seed/empty-lane"),
        "Open has no job: {:?}",
        ids(&report)
    );
    assert!(has(&report, "seed/dangling-ref"));
    let legacy = lint_compiled(&doc, Profile::LegacyAsset);
    let lane = legacy
        .findings
        .iter()
        .find(|f| f.rule == "seed/empty-lane")
        .unwrap();
    assert_eq!(
        lane.severity,
        Severity::Info,
        "legacy-asset lowers seed warnings"
    );
}

#[test]
fn meta_rules_fire_on_their_shapes() {
    let mut doc = minimal();
    doc["meta"]["slug"] = json!("fastyoke.tickets");
    doc["meta"]["spec_version"] = json!("2.0");
    doc["engine"] = json!({ "tables": [] });
    let report = lint_compiled(&doc, Profile::Tenant);
    assert!(has(&report, "meta/slug-shape"));
    assert!(has(&report, "meta/spec-version-unsupported"));
    assert!(has(&report, "meta/engine-in-tenant-mode"));
    assert!(!has(
        &lint_compiled(&doc, Profile::Internal),
        "meta/engine-in-tenant-mode"
    ));
    // A shipped listing installs through its installer, never the tenant path.
    assert!(!has(
        &lint_compiled(&doc, Profile::LegacyAsset),
        "meta/engine-in-tenant-mode"
    ));
}

#[test]
fn entity_rules_fire_on_their_shapes() {
    let mut doc = minimal();
    doc["entities"] = json!([{ "name": "Ticket", "fields": [
        { "key": "email", "type": "text" },
        { "key": "total", "type": "number" },
        { "key": "owner_id", "type": "text" },
        { "key": "company", "type": "text" }
    ]}]);
    doc["pages"] = json!([{ "slug": "home", "kind": "list_page", "entity_name": null, "blocks": [
        { "id": "l", "type": "entity_list", "config": { "entity_name": "Ticket", "columns": ["owner_id"] } },
        { "id": "r", "type": "entity_related_list", "config": { "related_entity_name": "Ticket", "filter_field": "company" } }
    ]}]);
    let report = lint_compiled(&doc, Profile::Tenant);
    for rule in [
        "entity/pii-unmarked",
        "entity/money-as-number",
        "entity/raw-id-column",
        "entity/name-keyed-relationship",
    ] {
        assert!(has(&report, rule), "{rule} missing from {:?}", ids(&report));
    }
}

#[test]
fn query_rules_fire_on_their_shapes() {
    let mut doc = minimal();
    doc["entities"] = json!([
        { "name": "Ticket", "fields": [{ "key": "owner", "type": "text" }, { "key": "n", "type": "number" }] },
        { "name": "Payment", "kind": "ledger", "fields": [{ "key": "amount", "type": "money" }] }
    ]);
    let col = |f: &str| json!({ "Col": { "source": 0, "path": { "TopLevel": f } } });
    doc["queries"] = json!([
        { "name": "mine", "params": [{ "name": "who", "type": "text" }], "stmt": { "Select": {
            "from": { "Entity": { "name": "Ticket" } }, "projections": ["Star"], "joins": [],
            "filter": { "BinOp": ["And",
                { "BinOp": ["Eq", col("owner"), { "Param": "who" }] },
                { "BinOp": ["And",
                    { "BinOp": ["Eq", col("nope"), { "Literal": { "String": "x" } }] },
                    { "BinOp": ["Gt", col("n"), { "Literal": { "String": "ten" } }] }] }] },
            "group_by": [], "having": null, "order": [], "limit": null, "offset": null } } },
        { "name": "ghosts", "params": [], "stmt": { "Select": {
            "from": { "Entity": { "name": "Ghost" } }, "projections": ["Star"], "joins": [],
            "filter": null, "group_by": [], "having": null, "order": [], "limit": 5, "offset": null } } },
        { "name": "log", "params": [], "stmt": { "Select": {
            "from": { "BuiltIn": "EventLog" }, "projections": ["Star"], "joins": [],
            "filter": null, "group_by": [], "having": null, "order": [], "limit": 5, "offset": null } } }
    ]);
    doc["pages"] = json!([{ "slug": "home", "kind": "list_page", "entity_name": null, "blocks": [
        { "id": "l", "type": "entity_list", "config": { "query": "mine", "args": { "extra": { "Param": "me" } }, "columns": ["owner"] } },
        { "id": "s", "type": "stat", "config": { "query": "log", "args": {}, "label": "Events" } }
    ]}]);
    doc["boards"][0]["transitions"][0]["actions"] = json!([
        { "action_type": "DAL_EXEC", "payload_template": { "Update": { "target": { "name": "Payment" },
            "set": [["amount", { "Literal": { "Integer": 1 } }]], "filter": null } } },
        { "action_type": "DAL_EXEC", "payload_template": { "Delete": { "target": { "name": "jobs" }, "filter": null } } },
        { "action_type": "DAL_EXEC", "payload_template": { "FsmFire": { "entity": "Ticket", "id": null, "event": "close",
            "payload": { "x": 1 }, "where": null } } },
        { "action_type": "FROBNICATE", "payload_template": {} }
    ]);
    let report = lint_compiled(&doc, Profile::Tenant);
    for rule in [
        "query/unknown-entity",
        "query/unknown-field",
        "query/type-mismatch",
        "query/write-to-builtin",
        "query/ledger-mutation",
        "query/unbounded-write",
        "query/unbounded-select",
        "query/param-unbound",
        "query/builtin-in-page-position",
        "effect/fire-with-payload",
        "effect/unknown-verb",
    ] {
        assert!(has(&report, rule), "{rule} missing from {:?}", ids(&report));
    }
    // Both directions of param-unbound: `who` unpassed, `extra` undeclared.
    let unbound: Vec<&str> = report
        .findings
        .iter()
        .filter(|f| f.rule == "query/param-unbound")
        .map(|f| f.message.as_str())
        .collect();
    assert_eq!(unbound.len(), 2, "{unbound:?}");
}

#[test]
fn effect_rules_fire_on_their_shapes() {
    let mut doc = minimal();
    doc["scripts"] = json!([
        { "name": "reader", "kind": "action", "grants": [], "source": "export function run() { return db.from('Ticket').rows(); }" },
        { "name": "writer", "kind": "action", "grants": ["read", "write", "fsm"], "source": "export function run() { return db.from('Ticket').rows(); }" }
    ]);
    doc["pages"] = json!([{ "slug": "home", "kind": "list_page", "entity_name": null, "blocks": [
        { "id": "a", "type": "action_button", "config": { "label": "Go", "visible_when": { "kind": "related_count", "entity": "Note", "op": ">", "n": 0, "where": null } } }
    ]}]);
    let report = lint_compiled(&doc, Profile::Tenant);
    assert!(has(&report, "effect/script-grant-missing"));
    assert!(has(&report, "effect/script-grant-unused"));
    assert!(has(&report, "effect/set-expression-in-browser-position"));
    assert!(
        !has(&report, "effect/script-grant-tier"),
        "no tier known, no gate"
    );

    let mut input = from_compiled(&doc);
    input.tier = Some(crate::input::Tier::Pro);
    let gated = lint(&input, Profile::Tenant);
    let tier: Vec<&str> = gated
        .findings
        .iter()
        .filter(|f| f.rule == "effect/script-grant-tier")
        .map(|f| f.message.as_str())
        .collect();
    assert_eq!(tier.len(), 2, "write and fsm need Team: {tier:?}");
}

#[test]
fn draft_lowers_every_error_but_the_three_the_canvas_needs() {
    let mut doc = minimal();
    doc["boards"][0]["transitions"] = json!([
        { "event": "close", "from": "Open", "to": "Nowhere", "guard": null },
        { "event": "close", "from": "Open", "to": "Closed", "guard": null }
    ]);
    let report = lint_compiled(&doc, Profile::Draft);
    let unknown = report
        .findings
        .iter()
        .find(|f| f.rule == "fsm/unknown-state")
        .unwrap();
    assert_eq!(unknown.severity, Severity::Error);
    let suggestion = unknown
        .suggestion
        .as_ref()
        .expect("declare the missing state");
    assert_eq!(
        suggestion.ops,
        vec![json!({ "op": "add_state", "board": "Ticket", "name": "Nowhere" })]
    );
    let dup = report
        .findings
        .iter()
        .find(|f| f.rule == "fsm/duplicate-transition")
        .unwrap();
    assert_eq!(dup.severity, Severity::Warning);
}

#[test]
fn a_suggestion_is_present_only_when_one_edit_is_safe() {
    let mut orphan = minimal();
    orphan["boards"][0]["states"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "name": "Forgotten", "is_initial": false }));
    let report = lint_compiled(&orphan, Profile::Tenant);
    let forgotten = report
        .findings
        .iter()
        .find(|f| f.rule == "fsm/orphan-state")
        .unwrap();
    assert_eq!(
        forgotten.suggestion.as_ref().unwrap().ops,
        vec![json!({ "op": "delete_state", "board": "Ticket", "name": "Forgotten" })]
    );

    let mut dead = minimal();
    dead["boards"][0]["states"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "name": "Stuck", "is_initial": false }));
    dead["boards"][0]["transitions"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "event": "stick", "from": "Open", "to": "Stuck", "guard": null }));
    let dead_report = lint_compiled(&dead, Profile::Tenant);
    assert!(dead_report
        .findings
        .iter()
        .find(|f| f.rule == "fsm/dead-end-state")
        .unwrap()
        .suggestion
        .is_none());

    let mut side = minimal();
    side["boards"][0]["states"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "name": "Side", "is_initial": false }));
    side["boards"][0]["transitions"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "event": "leave", "from": "Side", "to": "Closed", "guard": null }));
    let side_report = lint_compiled(&side, Profile::Tenant);
    assert!(side_report
        .findings
        .iter()
        .find(|f| f.rule == "fsm/unreachable-state")
        .unwrap()
        .suggestion
        .is_none());

    let mut exit = minimal();
    exit["boards"][0]["transitions"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "event": "reopen", "from": "Closed", "to": "Open", "guard": null }));
    let exit_report = lint_compiled(&exit, Profile::Tenant);
    assert!(exit_report
        .findings
        .iter()
        .find(|f| f.rule == "fsm/terminal-has-exit")
        .unwrap()
        .suggestion
        .is_none());

    let mut cancelled = minimal();
    cancelled["boards"][0]["transitions"][0]["to"] = json!("Cancelled");
    let cancelled_report = lint_compiled(&cancelled, Profile::Tenant);
    assert!(cancelled_report
        .findings
        .iter()
        .find(|f| f.rule == "fsm/unknown-state")
        .unwrap()
        .suggestion
        .is_none());
}

#[test]
fn reconstructed_tolerates_a_legacy_cancelled_state() {
    let mut doc = minimal();
    doc["boards"][0]["states"][1]["name"] = json!("Cancelled");
    doc["boards"][0]["transitions"][0]["to"] = json!("Cancelled");
    doc["boards"][0]["terminal_states"] = json!(["Cancelled"]);
    let tenant = lint_compiled(&doc, Profile::Tenant);
    assert_eq!(
        tenant
            .findings
            .iter()
            .find(|f| f.rule == "fsm/cancelled-state")
            .unwrap()
            .severity,
        Severity::Error
    );
    let recon = lint_compiled(&doc, Profile::Reconstructed);
    assert_eq!(
        recon
            .findings
            .iter()
            .find(|f| f.rule == "fsm/cancelled-state")
            .unwrap()
            .severity,
        Severity::Warning
    );
}

#[test]
fn findings_are_ordered_and_the_report_round_trips() {
    let mut doc = minimal();
    doc["boards"][0]["transitions"] = json!([
        { "event": "b", "from": "Open", "to": "Zed", "guard": null },
        { "event": "a", "from": "Open", "to": "Yed", "guard": null }
    ]);
    let report = lint_compiled(&doc, Profile::Tenant);
    let mut sorted = report.findings.clone();
    sorted.sort_by(|a, b| (&a.rule, &a.path).cmp(&(&b.rule, &b.path)));
    assert_eq!(report.findings, sorted);
    let json = serde_json::to_string(&report).unwrap();
    let back: Report = serde_json::from_str(&json).unwrap();
    assert_eq!(back, report);
    assert_eq!(report.ruleset_version, crate::RULESET_VERSION);
    assert!(report.has_errors());
    assert!(report.message().unwrap().starts_with("fsm/"));
}

#[cfg(fastyoke_monorepo)]
#[test]
fn every_corpus_and_shipped_document_lints_without_panicking() {
    let mut count = 0;
    for (name, doc) in snapshots(LANG_CORPUS).into_iter().chain(snapshots(SHIPPED)) {
        for profile in Profile::ALL {
            let report = lint_compiled(&doc, *profile);
            for f in &report.findings {
                assert!(
                    crate::catalog::lookup(&f.rule).is_some(),
                    "{name}: unknown rule {}",
                    f.rule
                );
                assert!(
                    f.path.starts_with('/'),
                    "{name}: {} has a bad path {}",
                    f.rule,
                    f.path
                );
            }
        }
        count += 1;
    }
    assert!(
        count > 40,
        "expected the corpus and the sources, got {count}"
    );
}

#[cfg(fastyoke_monorepo)]
#[test]
fn the_language_corpus_reports_what_its_sources_say() {
    let docs = snapshots(LANG_CORPUS);
    let get = |name: &str| {
        docs.iter()
            .find(|(p, _)| p.ends_with(&format!("/{name}.yoke.json")))
            .map(|(_, d)| d)
            .unwrap()
    };
    // `writer` declares `read, write` and its sidecar is not inlined, so
    // the grant scan has nothing to say; `inline` has no grant and no db.
    let scripts = lint_compiled(get("scripts-grants"), Profile::Tenant);
    assert!(
        !has(&scripts, "effect/script-grant-missing"),
        "{:?}",
        ids(&scripts)
    );
    // Every guard form is well-formed under the tenant profile.
    let guards = lint_compiled(get("every-guard-form"), Profile::Tenant);
    assert!(!has(&guards, "fsm/malformed-guard"), "{:?}", ids(&guards));
    // The queries corpus declares `Lead` with fields and reads them.
    let queries = lint_compiled(get("queries"), Profile::Tenant);
    assert!(!has(&queries, "query/unknown-field"), "{:?}", ids(&queries));
    // The effects corpus writes to entities it never declares.
    let effects = lint_compiled(get("every-effect"), Profile::Tenant);
    assert!(has(&effects, "query/unknown-entity"), "{:?}", ids(&effects));
}

#[cfg(fastyoke_monorepo)]
/// The hub's conformance cases (copied under the language corpus) pin the
/// rule ids the crate reports under `tenant`; the hub's fourth conformance
/// layer and the wasm package's parity test assert the same lists.
#[test]
fn the_hub_conformance_cases_pin_their_findings() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../fastyoke-lang/corpus/hub");
    let mut paths: Vec<_> = std::fs::read_dir(dir)
        .expect("corpus/hub")
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    paths.sort();
    assert!(
        paths.len() >= 17,
        "the hub's cases are copied under corpus/hub"
    );
    for path in paths {
        let case: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let expected: Vec<String> = serde_json::from_value(case["findings"].clone()).unwrap();
        let mut ids: Vec<String> = lint_compiled(&case["doc"], Profile::Tenant)
            .findings
            .iter()
            .map(|f| f.rule.clone())
            .collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids, expected, "{}", path.display());
    }
}

#[test]
fn view_rules_fire_on_their_shapes() {
    let mut doc = minimal();
    doc["entities"] = json!([{ "name": "Ticket", "fields": [{ "key": "title", "type": "text" }] }]);
    let each = |limit: Value, children: Value| {
        json!({ "id": "e", "type": "each", "config": {
            "var": "t", "param_paths": [], "children": children,
            "source": { "Select": { "from": { "Entity": { "name": "Ticket" } }, "projections": ["Star"],
                        "joins": [], "filter": null, "group_by": [], "having": null, "order": [],
                        "limit": limit, "offset": null } } } })
    };
    doc["views"] = json!([
        { "name": "a", "params": [{ "name": "t", "kind": "entity", "of": "Ticket" }, { "name": "u", "kind": "entity", "of": "Ticket" }],
          "root": [
            { "id": "x", "type": "text", "config": { "value": { "var": "t.title" } } },
            { "id": "r", "type": "entity_related_list", "config": { "related_entity_name": "Ticket" } },
            { "id": "m", "type": "view", "config": { "view": "b", "args": { "t": { "Param": "t" } } } },
            each(json!(null), json!([each(json!(2), json!([each(json!(2), json!([]))]))]))
          ] },
        { "name": "b", "params": [{ "name": "t", "kind": "entity", "of": "Ticket" }],
          "root": [ { "id": "n", "type": "view", "config": { "view": "a", "args": { "t": { "Param": "t" } } } } ] },
        { "name": "lonely", "params": [{ "name": "t", "kind": "entity", "of": "Ticket" }],
          "root": [ { "id": "z", "type": "view", "config": { "view": "nope", "args": {} } } ] }
    ]);
    let report = lint_compiled(&doc, Profile::Tenant);
    for rule in [
        "view/unknown-view",
        "view/arity",
        "view/recursive-use",
        "view/each-depth",
        "view/unused-param",
        "view/never-used",
        "page/block-placement",
        "query/unbounded-select",
    ] {
        let paths: Vec<&str> = report.findings.iter().map(|f| f.path.as_str()).collect();
        assert!(
            has(&report, rule),
            "{rule} missing from {:?} at {paths:?}",
            ids(&report)
        );
    }
    let paths: Vec<&str> = report.findings.iter().map(|f| f.path.as_str()).collect();
    assert!(
        paths.iter().any(|p| p.starts_with("/views/0/root/1")),
        "{paths:?}"
    );
}

#[cfg(fastyoke_monorepo)]
#[test]
fn the_view_corpus_lints_clean_under_tenant() {
    let docs = snapshots(LANG_CORPUS);
    let (_, doc) = docs
        .iter()
        .find(|(p, _)| p.ends_with("/every-element-sugar.yoke.json"))
        .unwrap();
    let report = lint_compiled(doc, Profile::Tenant);
    // Every corpus source spells its app name bare, which `meta/slug-shape`
    // reports; nothing else may be an error.
    let errors: Vec<&str> = report
        .findings
        .iter()
        .filter(|f| f.severity == Severity::Error && f.rule != "meta/slug-shape")
        .map(|f| f.rule.as_str())
        .collect();
    assert!(errors.is_empty(), "{errors:?}");
    assert!(!has(&report, "view/never-used"), "{:?}", ids(&report));
}

fn with_component(props: &Value, grants: &Value, source: Option<&str>, views: &Value) -> Value {
    let mut doc = minimal();
    doc["scripts"] = json!([{
        "name": "checkout", "kind": "component", "props": props, "grants": grants,
        "path": "components/Checkout.tsx", "source": source,
    }]);
    doc["views"] = views.clone();
    doc
}

#[test]
fn component_rows_fire_on_the_shapes_the_design_forbids() {
    let db = with_component(
        &json!([]),
        &json!(["read"]),
        Some("export default () => null"),
        &json!([]),
    );
    assert!(has(
        &lint_compiled(&db, Profile::Tenant),
        "script/grant-kind"
    ));

    let mut sdk_on_compute = minimal();
    sdk_on_compute["scripts"] =
        json!([{ "name": "r", "kind": "compute", "grants": ["sdk:read"], "source": "x" }]);
    assert!(has(
        &lint_compiled(&sdk_on_compute, Profile::Tenant),
        "script/grant-kind"
    ));

    let dup = with_component(
        &json!([]),
        &json!(["sdk:read"]),
        Some("export default () => useState(0)"),
        &json!([{ "name": "checkout", "params": [{ "name": "t", "kind": "entity", "of": "Ticket" }], "root": [] }]),
    );
    assert!(has(
        &lint_compiled(&dup, Profile::Tenant),
        "script/duplicate-name"
    ));

    let missing = with_component(&json!([]), &json!(["sdk:read"]), None, &json!([]));
    let report = lint_compiled(&missing, Profile::Tenant);
    assert!(has(&report, "script/missing-sidecar"));
    assert!(report
        .findings
        .iter()
        .any(|f| f.rule == "script/missing-sidecar" && f.severity == Severity::Error));
    let legacy = lint_compiled(&missing, Profile::LegacyAsset);
    assert!(legacy
        .findings
        .iter()
        .any(|f| f.rule == "script/missing-sidecar" && f.severity == Severity::Warning));

    let projection = with_component(
        &json!([{ "name": "label", "type": "text" }, { "name": "extra", "type": "json" }]),
        &json!([]),
        Some("export default function Pad({ label }) { return <span>{label}</span>; }"),
        &json!([]),
    );
    let report = lint_compiled(&projection, Profile::Tenant);
    assert!(has(&report, "style/prefer-view"));
    assert!(has(&report, "style/untyped-prop"));
    assert!(
        !has(&report, "effect/script-grant-missing"),
        "{:?}",
        ids(&report)
    );

    let stateful = with_component(
        &json!([]),
        &json!([]),
        Some("const [n] = useState(0)"),
        &json!([]),
    );
    assert!(!has(
        &lint_compiled(&stateful, Profile::Tenant),
        "style/prefer-view"
    ));
    let granted = with_component(
        &json!([]),
        &json!(["sdk:write"]),
        Some("export default () => null"),
        &json!([]),
    );
    let report = lint_compiled(&granted, Profile::Tenant);
    assert!(
        !has(&report, "style/prefer-view") && !has(&report, "script/grant-kind"),
        "{:?}",
        ids(&report)
    );
}

#[test]
fn spa_page_shapes_are_checked_by_the_custom_page_rule() {
    let mut doc = minimal();
    doc["pages"] = json!([
        { "slug": "a", "kind": "spa", "entity_name": null, "blocks": [] },
        { "slug": "b", "kind": "list_page", "entity_name": null, "blocks": [], "spa_dir": "b/" },
        { "slug": "c", "kind": "spa", "entity_name": null, "blocks": [], "spa_dir": "c/",
          "ext_id": "fastyoke.tickets", "ext_page_path": "/c" },
        { "slug": "d", "kind": "spa", "entity_name": null, "blocks": [], "spa_dir": "d/",
          "grant": ["sdk:read"], "spa_files": { "d/index.tsx": "export default () => null" } }
    ]);
    let report = lint_compiled(&doc, Profile::Tenant);
    let bad: Vec<&str> = report
        .findings
        .iter()
        .filter(|f| f.rule == "page/custom-page-extension")
        .filter_map(|f| f.subject.as_ref().map(|s| s.id.as_str()))
        .collect();
    assert_eq!(bad, vec!["a", "b", "c"], "{:?}", ids(&report));
    assert!(!has(&report, "page/spa-entry"), "{:?}", ids(&report));
    assert!(
        !report
            .findings
            .iter()
            .any(|f| f.rule == "page/spa-without-grant"
                && f.subject.as_ref().is_some_and(|s| s.id == "d")),
        "{:?}",
        ids(&report)
    );
}

#[test]
fn a_guarantee_names_the_legal_path() {
    let mut doc = minimal();
    doc["boards"][0]["states"] = json!([
        { "name": "Dispatched", "is_initial": true },
        { "name": "EnRoute", "is_initial": false },
        { "name": "OnSite", "is_initial": false },
        { "name": "Closed", "is_initial": false },
        { "name": "PartsHold", "is_initial": false }
    ]);
    doc["boards"][0]["terminal_states"] = json!(["Closed"]);
    doc["boards"][0]["transitions"] = json!([
        { "event": "dispatch", "from": "Dispatched", "to": "EnRoute", "guard": null },
        { "event": "arrive", "from": "EnRoute", "to": "OnSite", "guard": null },
        { "event": "close", "from": "OnSite", "to": "Closed", "guard": null },
        { "event": "hold", "from": "OnSite", "to": "PartsHold", "guard": null, "aside": true },
        { "event": "release", "from": "PartsHold", "to": "OnSite", "guard": null, "aside": true }
    ]);
    doc["boards"][0]["guarantee"] = json!(["Dispatched", "EnRoute", "OnSite", "Closed"]);
    let clean = lint_compiled(&doc, Profile::Tenant);
    assert!(!has(&clean, "fsm/guarantee-gap"), "{:?}", ids(&clean));
    assert!(!has(&clean, "fsm/guarantee-skip"), "{:?}", ids(&clean));
    assert!(!has(&clean, "fsm/no-path-to-terminal"), "{:?}", ids(&clean));

    let mut gap = doc.clone();
    gap["boards"][0]["transitions"]
        .as_array_mut()
        .unwrap()
        .retain(|t| t["event"] != "dispatch");
    let gapped = lint_compiled(&gap, Profile::Tenant);
    let missing = gapped
        .findings
        .iter()
        .find(|f| f.rule == "fsm/guarantee-gap")
        .expect("gap");
    assert_eq!(
        missing.suggestion.as_ref().unwrap().ops,
        vec![json!({
            "op": "add_transition",
            "board": "Ticket",
            "event": "step_dispatched_en_route",
            "from": ["Dispatched"],
            "to": "EnRoute"
        })]
    );

    let mut skip = doc.clone();
    skip["boards"][0]["transitions"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "event": "skip", "from": "Dispatched", "to": "OnSite", "guard": null }));
    let jumped = lint_compiled(&skip, Profile::Tenant);
    let jump = jumped
        .findings
        .iter()
        .find(|f| f.rule == "fsm/guarantee-skip")
        .unwrap();
    assert_eq!(jump.suggestion.as_ref().unwrap().ops[0]["to"], "EnRoute");

    let mut back = doc.clone();
    back["boards"][0]["transitions"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "event": "return", "from": "OnSite", "to": "EnRoute", "guard": null }));
    let backward = lint_compiled(&back, Profile::Tenant);
    let moved = backward
        .findings
        .iter()
        .find(|f| f.rule == "fsm/guarantee-back")
        .unwrap();
    assert!(moved.suggestion.is_none());

    let mut side = doc.clone();
    side["boards"][0]["transitions"]
        .as_array_mut()
        .unwrap()
        .retain(|t| t["event"] != "hold");
    side["boards"][0]["transitions"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "event": "hold", "from": "OnSite", "to": "PartsHold", "guard": null }));
    assert!(has(
        &lint_compiled(&side, Profile::Tenant),
        "fsm/guarantee-aside"
    ));

    let mut lost = doc.clone();
    lost["boards"][0]["transitions"]
        .as_array_mut()
        .unwrap()
        .retain(|t| t["event"] != "release");
    let stuck = lint_compiled(&lost, Profile::Tenant);
    let path = stuck
        .findings
        .iter()
        .find(|f| f.rule == "fsm/no-path-to-terminal")
        .unwrap();
    assert_eq!(path.severity, Severity::Error);
    lost["boards"][0]["guarantee"] = json!([]);
    assert!(!has(
        &lint_compiled(&lost, Profile::Tenant),
        "fsm/no-path-to-terminal"
    ));
}

#[test]
fn a_write_grant_counts_only_writes_through_db() {
    let unused = |source: &str| {
        let mut doc = minimal();
        doc["scripts"] = json!([
            { "name": "s", "kind": "action", "grants": ["read", "write"], "source": source }
        ]);
        lint_compiled(&doc, Profile::Tenant)
            .findings
            .iter()
            .filter(|f| f.rule == "effect/script-grant-unused")
            .map(|f| f.message.clone())
            .collect::<Vec<_>>()
    };
    // A `Map`, a `Set` and an array splice are not database writes.
    let local = "export function run() { const seen = new Map(); seen.delete('a'); \
                 const s = new Set(); s.delete(1); ctx.cache.update(1); \
                 return db.from('Ticket').rows(); }";
    let found = unused(local);
    assert!(
        found.iter().any(|m| m.contains("`write`")),
        "a local `.delete(` is not a write: {found:?}"
    );
    // A helper's parameter counts only when the script passes `db` on.
    let helper = "function tidy(m) { m.delete('a'); }\n\
                  export function run() { tidy(new Map()); return db.from('Ticket').rows(); }";
    let found = unused(helper);
    assert!(
        found.iter().any(|m| m.contains("`write`")),
        "a helper that never receives db does not write: {found:?}"
    );
    // A destructuring of something unrelated to `db` is not a write.
    let local = "export function run() { const { cache } = ctx; cache.delete('db'); \
                 const label = 'db'; return db.from('Ticket').rows(); }";
    let found = unused(local);
    assert!(
        found.iter().any(|m| m.contains("`write`")),
        "an unrelated destructuring does not write: {found:?}"
    );
    // Real writes: a direct chain, a chain broken over lines, a builder
    // held in a variable (and reassigned), and a transaction.
    for source in [
        "export function run() { db.from('Note').insert({ body: 'x' }); }",
        "export function run() {\n  db.from('Lead')\n    .where('id', '=', ctx.record_id)\n    .update({ status: 'clean' });\n}",
        "export function run() { let q = db.from('Lead'); q = q.where('id', '=', 1); q.delete(); }",
        "export function run() { const rows = db?.from(\"Lead\").where(\"a\", \"=\", \")\").delete(); }",
        "export function run() { return db.transaction(() => 1); }",
        // A builder handed to a helper, as an argument, a held variable, an
        // arrow callback and an object property.
        "function save(b, row) { b.insert(row); }\nexport function run() { save(db.from('Note'), { body: 'x' }); }",
        "const purge = (q) => q.where('stale', '=', true).delete();\nexport function run() { const q = db.from('Lead'); purge(q); }",
        "export function run() { [db.from('A'), db.from('B')].forEach(t => t.update({ seen: true })); }",
        "function save({ db: store }) { store.from('Note').insert({}); }\nexport function run() { save({ db }); }",
        // Destructured and container-held builders.
        "export function run() { const { from } = db; from('Note').insert({}); }",
        "export function run() { const [a, b] = [db.from('A'), db.from('B')]; b.delete(); }",
        "export function run() { const ctx = { q: db.from('Lead') }; const { q } = ctx; q.update({ seen: true }); }",
        "export function run() { const store = { db }; store.db.from('Note').insert({}); }",
        "export function run() {\n  const { rows } = { rows: db\n    .from('Lead') };\n  rows.delete();\n}",
    ] {
        let found = unused(source);
        assert!(found.is_empty(), "{source}: {found:?}");
    }
}

#[test]
fn a_guarantee_gap_never_suggests_a_taken_event() {
    let mut doc = minimal();
    doc["boards"][0]["states"] = json!([
        { "name": "Dispatched", "is_initial": true },
        { "name": "EnRoute", "is_initial": false },
        { "name": "Closed", "is_initial": false }
    ]);
    doc["boards"][0]["terminal_states"] = json!(["Closed"]);
    let mut transitions = vec![
        json!({ "event": "arrive", "from": "EnRoute", "to": "Closed", "guard": null }),
        json!({ "event": "step_dispatched_en_route", "from": "Closed", "to": "Closed", "guard": null, "aside": true }),
    ];
    for n in 2..=50 {
        transitions.push(json!({
            "event": format!("step_dispatched_en_route_{n}"),
            "from": "Closed",
            "to": "Closed",
            "guard": null,
            "aside": true
        }));
    }
    doc["boards"][0]["transitions"] = json!(transitions);
    doc["boards"][0]["guarantee"] = json!(["Dispatched", "EnRoute", "Closed"]);
    let report = lint_compiled(&doc, Profile::Tenant);
    let gap = report
        .findings
        .iter()
        .find(|f| f.rule == "fsm/guarantee-gap")
        .expect("gap");
    assert_eq!(
        gap.suggestion.as_ref().unwrap().ops[0]["event"],
        "step_dispatched_en_route_51"
    );
}

#[test]
fn an_unstable_idempotency_atom_does_not_form_a_key() {
    let mut doc = minimal();
    doc["entities"] = json!([{
        "name": "Ticket",
        "fields": [{ "key": "opened_on", "type": "date" }]
    }]);
    doc["boards"][0]["idempotency"] = json!({ "parts": ["job", "event_timestamp"] });
    let report = lint_compiled(&doc, Profile::Tenant);
    let found = report
        .findings
        .iter()
        .find(|f| f.rule == "fsm/idempotency-unstable")
        .expect("the timestamp atom");
    assert_eq!(found.severity, Severity::Error);
    assert_eq!(
        found.suggestion.as_ref().unwrap().ops,
        vec![json!({ "op": "set_idempotency", "board": "Ticket", "parts": ["job"] })]
    );
    assert!(!idempotency_forms_key(
        &["job".into(), "event_timestamp".into()],
        &[]
    ));
    assert!(!idempotency_forms_key(
        &["job".into(), "opened_on".into()],
        &[("opened_on", "date")]
    ));
    assert!(idempotency_forms_key(
        &["job".into(), "event".into(), "client_key".into()],
        &[]
    ));

    let mut dated = doc.clone();
    dated["boards"][0]["idempotency"] = json!({ "parts": ["job", "opened_on"] });
    assert!(has(
        &lint_compiled(&dated, Profile::Tenant),
        "fsm/idempotency-unstable"
    ));
}

#[test]
fn infer_names_both_outcomes_and_refuses_pii_and_ce() {
    let doc = json!({
        "meta": {
            "slug": "intake",
            "name": "Intake",
            "spec_version": "1.0",
            "classification": "pure_declarative"
        },
        "entities": [{
            "name": "Visit",
            "fields": [
                {"key": "notes", "type": "longtext", "is_pii": true},
                {"key": "summary", "type": "text"},
                {"key": "urgency", "type": "enum", "options": ["low", "high"]}
            ]
        }],
        "boards": [{
            "entity_name": "Visit",
            "states": [
                {"name": "IntakePending", "is_initial": true},
                {"name": "Triaged"},
                {"name": "HumanReviewPending"}
            ],
            "terminal_states": ["Triaged", "HumanReviewPending"],
            "transitions": [{
                "event": "capture",
                "from": "IntakePending",
                "to": "Triaged",
                "fail_state": "HumanReviewPending",
                "actions": [{
                    "action_type": "INFER",
                    "payload_template": {
                        "prompt": "Summarize",
                        "from": ["notes"],
                        "schema": [
                            {"name": "summary", "type": "text"},
                            {"name": "urgency", "type": "enum", "options": ["low", "high"]},
                            {"name": "scan", "type": "file"}
                        ],
                        "timeout_secs": 5,
                        "into": ["summary", "urgency"]
                    }
                }]
            }]
        }]
    });
    let report = lint_compiled(&doc, Profile::Tenant);
    assert!(has(&report, "effect/infer-over-pii"), "{:?}", ids(&report));
    assert!(
        has(&report, "effect/infer-requires-ee"),
        "{:?}",
        ids(&report)
    );
    assert!(
        has(&report, "effect/infer-schema-type"),
        "{:?}",
        ids(&report)
    );
    let mut input = from_compiled(&doc);
    input.infer_entitled = true;
    let entitled = lint(&input, Profile::Tenant);
    assert!(!has(&entitled, "effect/infer-requires-ee"));
    assert!(has(&entitled, "effect/infer-over-pii"));

    let mut guaranteed = doc.clone();
    guaranteed["entities"][0]["fields"][0]["is_pii"] = json!(false);
    guaranteed["boards"][0]["transitions"][0]["actions"][0]["payload_template"]["schema"] = json!([
        {"name": "summary", "type": "text"},
        {"name": "urgency", "type": "enum", "options": ["low", "high"]}
    ]);
    guaranteed["boards"][0]["guarantee"] = json!(["IntakePending", "Triaged"]);
    let off = lint_compiled(&guaranteed, Profile::Tenant);
    assert!(has(&off, "fsm/infer-fail"), "{:?}", ids(&off));
    guaranteed["boards"][0]["transitions"][0]["aside"] = json!(true);
    let escaped = lint_compiled(&guaranteed, Profile::Tenant);
    assert!(!has(&escaped, "fsm/infer-fail"), "{:?}", ids(&escaped));
}

#[test]
fn the_clinical_profile_turns_the_personal_data_rules_on_together() {
    let doc = json!({
        "meta": {
            "slug": "intake",
            "name": "Intake",
            "spec_version": "1.0",
            "classification": "pure_declarative"
        },
        "entities": [{
            "name": "Visit",
            "fields": [
                {"key": "email", "type": "text"},
                {"key": "ssn", "type": "text", "is_pii": true},
                {"key": "notes", "type": "longtext", "is_pii": true, "mask_except": ["Nurse"]},
                {"key": "summary", "type": "text"}
            ]
        }],
        "boards": [{
            "entity_name": "Visit",
            "states": [
                {"name": "IntakePending", "is_initial": true},
                {"name": "Triaged"},
                {"name": "HumanReviewPending"}
            ],
            "terminal_states": ["Triaged", "HumanReviewPending"],
            "transitions": [{
                "event": "capture",
                "from": "IntakePending",
                "to": "Triaged",
                "actions": [{
                    "action_type": "INFER",
                    "payload_template": {
                        "from": ["ssn"],
                        "schema": [{"name": "summary", "type": "text"}],
                        "timeout_secs": 5,
                        "into": ["summary"]
                    }
                }]
            }]
        }]
    });
    let clinical = lint_compiled(&doc, Profile::Clinical);
    let mut clinical_ids = ids(&clinical);
    clinical_ids.sort_unstable();
    assert_eq!(
        clinical_ids,
        vec![
            "effect/infer-over-pii",
            "entity/pii-unmarked",
            "entity/pii-unmasked",
            "fsm/infer-fail",
        ]
    );
    let unmarked = clinical
        .findings
        .iter()
        .find(|finding| finding.rule == "entity/pii-unmarked")
        .expect("pii");
    assert_eq!(unmarked.severity, Severity::Info);
    let mask_gap = clinical
        .findings
        .iter()
        .find(|finding| finding.rule == "entity/pii-unmasked")
        .expect("mask");
    assert_eq!(mask_gap.severity, Severity::Error);
    assert_eq!(
        mask_gap.subject.as_ref().map(|subject| subject.id.as_str()),
        Some("Visit.ssn")
    );

    let tenant = lint_compiled(&doc, Profile::Tenant);
    assert!(!has(&tenant, "entity/pii-unmasked"), "{:?}", ids(&tenant));
    assert!(has(&tenant, "effect/infer-requires-ee"));

    let mut masked = doc.clone();
    masked["entities"][0]["fields"][0]["is_pii"] = json!(true);
    masked["entities"][0]["fields"][0]["mask_except"] = json!(["Nurse"]);
    masked["entities"][0]["fields"][1]["mask_except"] = json!(["Nurse"]);
    masked["boards"][0]["transitions"][0]["fail_state"] = json!("HumanReviewPending");
    masked["boards"][0]["transitions"][0]["actions"][0]["payload_template"]["from"] =
        json!(["summary"]);
    let quiet = lint_compiled(&masked, Profile::Clinical);
    assert!(quiet.findings.is_empty(), "{:?}", ids(&quiet));
}

/// On a bare schema every finding's path is a JSON pointer into that
/// schema: no `/boards/0` prefix, and a state of an object-form `states`
/// is addressed by its (escaped) name rather than an iteration index.
#[test]
fn bare_schema_findings_point_into_the_schema() {
    let transitions = json!([
        { "event": "go", "from": "Open", "to": "Done" },
        { "event_type": "go", "from": "Open", "to": "Done" },
        { "event_type": "back", "from": "Done", "to": "Open" }
    ]);
    let schemas = [
        json!({
            "entity_name": "Order",
            "initial": "Open",
            "terminal_states": ["Done"],
            "states": ["Open", "Done", "cancelled", "a/b~c"],
            "transitions": transitions
        }),
        json!({
            "entity_name": "Order",
            "initial": "Open",
            "terminal_states": ["Done"],
            "states": { "Open": {}, "Done": {}, "cancelled": {}, "a/b~c": {} },
            "transitions": transitions
        }),
    ];
    for schema in schemas {
        let report = lint(&from_schema_json(&schema), Profile::Schema);
        assert!(report.findings.len() >= 4, "{:#?}", report.findings);
        for finding in &report.findings {
            assert!(
                !finding.path.starts_with("/boards"),
                "{} {}",
                finding.rule,
                finding.path
            );
            // A finding about a missing key (`fsm/idempotency-omitted`)
            // points where the key would go, so its parent must exist.
            let parent = finding.path.rsplit_once('/').map_or("", |(p, _)| p);
            assert!(
                finding.path.is_empty()
                    || schema.pointer(&finding.path).is_some()
                    || schema.pointer(parent).is_some(),
                "{} points at {} which the schema does not have",
                finding.rule,
                finding.path
            );
        }
        assert!(
            report
                .findings
                .iter()
                .any(|f| f.path.contains("a~1b~0c") || f.path == "/states/3"),
            "{:#?}",
            report.findings
        );
    }
    // A compiled document's pointers keep their `/boards/<i>` prefix.
    let compiled = json!({ "boards": [{
        "entity_name": "Order",
        "states": [{ "name": "Open", "is_initial": true }, { "name": "stray" }],
        "transitions": []
    }] });
    let report = lint(&from_compiled(&compiled), Profile::Internal);
    assert!(
        report
            .findings
            .iter()
            .any(|f| f.path == "/boards/0/states/1"),
        "{:#?}",
        report.findings
    );
}

// ── playbook/* ──────────────────────────────────────────────────────────

fn pcol(name: &str) -> Value {
    json!({ "Col": { "source": 0, "path": { "TopLevel": name } } })
}

#[allow(clippy::needless_pass_by_value)] // `json!` reads its operands
fn eq(a: Value, b: Value) -> Value {
    json!({ "BinOp": ["Eq", a, b] })
}

fn run_scope() -> Value {
    eq(pcol("playbook_run_id"), json!({ "Param": "this" }))
}

#[allow(clippy::needless_pass_by_value)] // `json!` reads its operands
fn count_clause(label: &str, entity: &str, filter: Value) -> Value {
    json!({ "label": label, "agg": "count", "source": { "entity": entity },
            "where": filter, "op": ">=", "n": 1 })
}

#[allow(clippy::needless_pass_by_value)] // `json!` reads its operands
fn gate(clause: Value) -> Value {
    json!({ "kind": "related_all", "clauses": [clause] })
}

/// `all <entity> where <filter> are Approved`, lowered.
#[allow(clippy::needless_pass_by_value)] // `json!` reads its operands
fn all_are_clause(filter: Value) -> Value {
    json!({ "label": "all", "agg": "count", "source": { "builtin": "Jobs" },
            "where": { "BinOp": ["And",
                { "BinOp": ["Ne", pcol("current_state"), { "Literal": { "String": "Approved" } }] },
                { "InSubquery": [{ "path": { "TopLevel": "context_record_id" }, "source": 0 },
                    { "from": { "Entity": "permit" }, "projections": [], "filter": filter }] }
            ] },
            "op": "==", "n": 0 })
}

/// A Playbook overlay whose run board gates every forward stage.
fn playbook_doc() -> Value {
    let mut doc = minimal();
    doc["catalog"] = json!({ "kind": "playbook" });
    let scoped = gate(count_clause("Tasks", "task", run_scope()));
    let edge = |event: &str, from: &str, to: &str, guard: &Value| json!({ "event": event, "from": from, "to": to, "guard": guard });
    let states: Vec<Value> = [
        "Scoping",
        "Planning",
        "Executing",
        "Verifying",
        "Closing",
        "Closed",
    ]
    .iter()
    .map(|s| json!({ "name": s, "is_initial": *s == "Scoping" }))
    .collect();
    doc["boards"] = json!([{
        "entity_name": "sample_launch_run",
        "states": states,
        "transitions": [
            edge("confirm_scope", "Scoping", "Planning", &scoped),
            edge("start_execution", "Planning", "Executing", &scoped),
            edge("replan", "Executing", "Planning", &Value::Null),
            edge("start_verification", "Executing", "Verifying", &scoped),
            edge("start_closing", "Verifying", "Closing", &scoped),
            edge("close", "Closing", "Closed", &scoped)
        ],
        "terminal_states": ["Closed"],
        "idempotency": { "parts": ["job", "event", "client_key"] }
    }]);
    doc
}

fn playbook_ids(doc: &Value) -> Vec<String> {
    lint_compiled(doc, Profile::Tenant)
        .findings
        .iter()
        .filter(|f| f.rule.starts_with("playbook/"))
        .map(|f| f.rule.clone())
        .collect()
}

#[test]
fn a_complete_playbook_board_is_clean() {
    assert_eq!(playbook_ids(&playbook_doc()), Vec::<String>::new());
}

#[test]
fn a_playbook_gate_must_count_only_this_run() {
    let set_guard = |doc: &mut Value, guard: Value| {
        doc["boards"][0]["transitions"][1]["guard"] = guard;
    };
    let unscoped = [
        gate(count_clause(
            "Permits",
            "permit",
            eq(pcol("owner"), json!({ "Param": "this" })),
        )),
        gate(count_clause("Permits", "permit", Value::Null)),
        gate(all_are_clause(Value::Null)),
        gate(
            json!({ "label": "Stock", "agg": "count", "source": { "builtin": "InventoryStock" },
                    "where": eq(pcol("location_id"), json!({ "Literal": { "String": "x" } })),
                    "op": ">=", "n": 1 }),
        ),
        json!({ "kind": "related_count", "entity": "permit", "where": null, "op": ">=", "n": 1 }),
    ];
    for guard in unscoped {
        let mut doc = playbook_doc();
        set_guard(&mut doc, guard.clone());
        assert_eq!(
            playbook_ids(&doc),
            vec!["playbook/gate-unscoped"],
            "{guard}"
        );
        // The same document without the playbook kind has no playbook finding.
        doc["catalog"] = Value::Null;
        assert!(playbook_ids(&doc).is_empty(), "{guard}");
    }
    let scoped = [
        gate(all_are_clause(run_scope())),
        gate(
            json!({ "label": "Stock", "agg": "count", "source": { "builtin": "InventoryStock" },
                    "where": { "BinOp": ["And",
                        eq(json!({ "Param": "this.location" }), pcol("location_id")),
                        { "BinOp": ["Gt", pcol("on_hand"), { "Literal": { "Int": 0 } }] }] },
                    "op": ">=", "n": 1 }),
        ),
        json!({ "kind": "related_count", "entity": "permit", "where": run_scope(), "op": ">=", "n": 1 }),
    ];
    for guard in scoped {
        let mut doc = playbook_doc();
        set_guard(&mut doc, guard.clone());
        assert!(playbook_ids(&doc).is_empty(), "{guard}");
    }
}

#[test]
fn every_playbook_stage_is_gated() {
    let mut doc = playbook_doc();
    doc["boards"][0]["transitions"][3]["guard"] = Value::Null;
    assert_eq!(playbook_ids(&doc), vec!["playbook/stage-ungated"]);
    doc["catalog"] = Value::Null;
    assert!(playbook_ids(&doc).is_empty());

    // No run board at all.
    let mut doc = minimal();
    doc["catalog"] = json!({ "kind": "playbook" });
    assert_eq!(playbook_ids(&doc), vec!["playbook/stage-ungated"]);
}

/// A Playbook with its own stages (Workbench): a `<slug>_run` board whose
/// declared state order defines forward moves.
fn renamed_playbook_doc() -> Value {
    let mut doc = minimal();
    doc["catalog"] = json!({ "kind": "playbook" });
    let scoped = gate(count_clause("Tasks", "task", run_scope()));
    let edge = |event: &str, from: &str, to: &str, guard: &Value| json!({ "event": event, "from": from, "to": to, "guard": guard });
    let states: Vec<Value> = ["Prepare", "Plan", "Build", "Done"]
        .iter()
        .map(|s| json!({ "name": s, "is_initial": *s == "Prepare" }))
        .collect();
    doc["boards"] = json!([{
        "entity_name": "renamed_stages_run",
        "states": states,
        "transitions": [
            edge("plan", "Prepare", "Plan", &scoped),
            edge("build", "Plan", "Build", &scoped),
            edge("rethink", "Build", "Plan", &Value::Null),
            edge("finish", "Build", "Done", &scoped)
        ],
        "terminal_states": ["Done"],
        "idempotency": { "parts": ["job", "event", "client_key"] }
    }]);
    doc
}

#[test]
fn a_playbook_with_its_own_stages_gates_every_forward_move() {
    assert_eq!(
        playbook_ids(&renamed_playbook_doc()),
        Vec::<String>::new(),
        "a back-move needs no gate"
    );

    let mut doc = renamed_playbook_doc();
    doc["boards"][0]["transitions"][1]["guard"] = Value::Null;
    assert_eq!(playbook_ids(&doc), vec!["playbook/stage-ungated"]);

    // A stage nothing moves forward into.
    let mut doc = renamed_playbook_doc();
    doc["boards"][0]["transitions"][3]["from"] = json!("Plan");
    doc["boards"][0]["transitions"][1]["to"] = json!("Done");
    assert!(playbook_ids(&doc).contains(&"playbook/stage-ungated".to_owned()));

    // Not a `_run` entity: no run board.
    let mut doc = renamed_playbook_doc();
    doc["boards"][0]["entity_name"] = json!("project");
    assert_eq!(playbook_ids(&doc), vec!["playbook/stage-ungated"]);
}

/// A Workbench draft on the default six stages names its moves itself; it is
/// held to "every forward move gated", not to the first-party move names.
#[test]
fn a_six_stage_playbook_with_its_own_move_names_is_checked_by_order() {
    let mut doc = playbook_doc();
    let names = [
        "to_planning",
        "to_executing",
        "back",
        "to_verifying",
        "to_closing",
        "to_closed",
    ];
    for (i, n) in names.iter().enumerate() {
        doc["boards"][0]["transitions"][i]["event"] = json!(n);
    }
    assert_eq!(playbook_ids(&doc), Vec::<String>::new());
    doc["boards"][0]["transitions"][5]["guard"] = Value::Null;
    assert_eq!(playbook_ids(&doc), vec!["playbook/stage-ungated"]);
}
