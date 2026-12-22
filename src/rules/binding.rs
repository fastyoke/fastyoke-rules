// SPDX-FileCopyrightText: 2026 FastYoke, Inc.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! `binding/*` — primitive bindings: the Studio's Automations panel wires a
//! built-in primitive (an aggregator, a field mutator) to a trigger.
//!
//! A rollup is several `fastyoke.aggregator` bindings sharing one config:
//! one per event that can change the total. The primitive recomputes the
//! parent only when a trigger fires, so a missing trigger is a total that
//! silently drifts — nothing fails. These rules name the gap.

use std::collections::BTreeSet;

use serde_json::Value;

use super::{finding, Rule};
use crate::input::{Binding, Entity, RuleInput};
use crate::report::{Finding, Subject};

/// The primitive slug of a rollup: it recomputes a parent field from its
/// child rows when a trigger fires.
const AGGREGATOR: &str = "fastyoke.aggregator";
/// The primitive slug that writes one field of a target record (set or
/// add a delta) when a trigger fires.
const FIELD_MUTATOR: &str = "fastyoke.field_mutator";

/// Columns every entity record answers to.
const UNIVERSAL_COLUMNS: &[&str] = &["id", "created_at", "updated_at", "state", "current_state"];

/// The rollup id convention's group prefix: `rollup:<entity>.<field>:`.
const ROLLUP_PREFIX: &str = "rollup:";

/// The string at `config[key]`, or `None` when it is missing or not a
/// string.
fn cfg_str<'a>(config: &'a Value, key: &str) -> Option<&'a str> {
    config.get(key).and_then(Value::as_str)
}

/// The aggregator bindings grouped by identical config, in first-seen
/// order: each group is one rollup.
fn rollups(input: &RuleInput) -> Vec<Vec<&Binding>> {
    let mut groups: Vec<Vec<&Binding>> = Vec::new();
    for b in input.bindings.iter().filter(|b| b.primitive == AGGREGATOR) {
        match groups
            .iter_mut()
            .find(|g| g.first().is_some_and(|f| f.config == b.config))
        {
            Some(group) => group.push(b),
            None => groups.push(vec![b]),
        }
    }
    groups
}

/// `var` operands of a `JSONLogic` expression, first path segment only.
pub(crate) fn logic_vars(logic: &Value, out: &mut BTreeSet<String>) {
    match logic {
        Value::Object(map) => {
            for (op, arg) in map {
                if op == "var" {
                    let name = match arg {
                        Value::Array(list) => list.first().and_then(Value::as_str),
                        other => other.as_str(),
                    };
                    if let Some(first) = name.and_then(|n| n.split('.').next()) {
                        if !first.is_empty() {
                            out.insert(first.to_owned());
                        }
                    }
                } else {
                    logic_vars(arg, out);
                }
            }
        }
        Value::Array(list) => list.iter().for_each(|v| logic_vars(v, out)),
        _ => {}
    }
}

/// The child fields a rollup's value depends on: the aggregated field
/// and every field its `where` reads. (The link field is not among them:
/// moving a row to another parent is a reparent, which a field-change
/// trigger on the link recomputes for the new parent only.)
pub(crate) fn rollup_reads(config: &Value) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    if let Some(field) = cfg_str(config, "source_field").filter(|f| !f.is_empty()) {
        out.insert(field.to_owned());
    }
    if let Some(logic) = config.get("where") {
        logic_vars(logic, &mut out);
    }
    out
}

/// What a rollup group lacks: its `on_record_delete` (when it has an
/// `on_record_create`), and the fields it reads that no `on_field_change`
/// watches. Studio's `missingTriggers` mirrors this against the fixture
/// `regenerate_rollup_trigger_cases` writes.
pub(crate) fn rollup_gaps(group: &[&Binding]) -> (bool, Vec<String>) {
    let has = |kind: &str| group.iter().any(|b| b.trigger_kind == kind);
    let missing_delete = has("on_record_create") && !has("on_record_delete");
    let watched: BTreeSet<&str> = group
        .iter()
        .filter(|b| b.trigger_kind == "on_field_change")
        .filter_map(|b| b.trigger_field.as_deref())
        .collect();
    let fields = group.first().map_or_else(Vec::new, |first| {
        rollup_reads(&first.config)
            .into_iter()
            .filter(|f| !watched.contains(f.as_str()))
            .collect()
    });
    (missing_delete, fields)
}

/// `parent_entity.target_field` naming a rollup in a message, with `?` for
/// either part the config lacks.
fn rollup_label(config: &Value) -> String {
    format!(
        "{}.{}",
        cfg_str(config, "parent_entity").unwrap_or("?"),
        cfg_str(config, "target_field").unwrap_or("?")
    )
}

/// The rollup's parent entity as a finding subject, or `None` when the
/// config names no `parent_entity`.
fn subject_of(config: &Value) -> Option<Subject> {
    cfg_str(config, "parent_entity").map(|e| Subject::new("entity", e))
}

/// The JSON pointer of binding `b` in the document.
fn path_of(b: &Binding) -> String {
    format!("/primitive_bindings/{}", b.index)
}

/// A rollup that adds created rows but never subtracts deleted ones.
#[derive(Debug)]
pub struct RollupMissingDelete;
impl Rule for RollupMissingDelete {
    fn id(&self) -> &'static str {
        "binding/rollup-missing-delete"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for group in rollups(input) {
            let (Some(first), (true, _)) = (group.first(), rollup_gaps(&group)) else {
                continue;
            };
            out.push(finding(
                self,
                path_of(first),
                subject_of(&first.config),
                format!(
                    "rollup {} recomputes when a {} is created but not when one is deleted",
                    rollup_label(&first.config),
                    cfg_str(&first.config, "source_entity").unwrap_or("row"),
                ),
            ));
        }
    }
}

/// A rollup that reads a child field no trigger watches.
#[derive(Debug)]
pub struct RollupMissingFieldChange;
impl Rule for RollupMissingFieldChange {
    fn id(&self) -> &'static str {
        "binding/rollup-missing-field-change"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for group in rollups(input) {
            let Some(first) = group.first() else {
                continue;
            };
            for field in rollup_gaps(&group).1 {
                out.push(finding(
                    self,
                    path_of(first),
                    subject_of(&first.config),
                    format!(
                        "rollup {} reads {}.{field}, but no on_field_change trigger watches it",
                        rollup_label(&first.config),
                        cfg_str(&first.config, "source_entity").unwrap_or("row"),
                    ),
                ));
            }
        }
    }
}

/// Bindings named as one rollup (`rollup:<entity>.<field>:…`) whose
/// configs differ.
#[derive(Debug)]
pub struct RollupConfigMismatch;
impl Rule for RollupConfigMismatch {
    fn id(&self) -> &'static str {
        "binding/rollup-config-mismatch"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        let mut seen: Vec<(&str, &Binding)> = Vec::new();
        for b in input.bindings.iter().filter(|b| b.primitive == AGGREGATOR) {
            let Some(group) = b
                .binding_id
                .as_deref()
                .and_then(|id| id.strip_prefix(ROLLUP_PREFIX))
                .and_then(|rest| rest.rsplit_once(':'))
                .map(|(group, _)| group)
            else {
                continue;
            };
            match seen.iter().find(|(g, _)| *g == group) {
                Some((_, first)) if first.config != b.config => out.push(finding(
                    self,
                    path_of(b),
                    subject_of(&b.config),
                    format!(
                        "binding '{}' is named as rollup {group} but its config differs from '{}'",
                        b.binding_id.as_deref().unwrap_or_default(),
                        first.binding_id.as_deref().unwrap_or_default(),
                    ),
                )),
                Some(_) => {}
                None => seen.push((group, b)),
            }
        }
    }
}

/// A binding naming a field its entity does not declare. A warning, not
/// an error: record payloads are schemaless, so a primitive can keep a
/// deliberately undeclared counter (Performance Reviews' `nudge_count`);
/// what it catches is the typo — a lookup path or trigger field that
/// matches nothing and so silently never fires.
#[derive(Debug)]
pub struct UnknownField;
impl Rule for UnknownField {
    fn id(&self) -> &'static str {
        "binding/unknown-field"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for b in &input.bindings {
            for (entity, field, role) in referenced_fields(b) {
                // An entity the document does not declare (or declares
                // without fields) may come from a listing it requires.
                let Some(decl) = input.entity(entity).filter(|e| !e.fields.is_empty()) else {
                    continue;
                };
                if declares(decl, field) {
                    continue;
                }
                out.push(finding(
                    self,
                    path_of(b),
                    Some(Subject::new("entity", entity)),
                    format!(
                        "binding '{}' {role} {entity}.{field}, which {entity} does not declare",
                        b.binding_id.as_deref().unwrap_or(&b.primitive),
                    ),
                ));
            }
        }
    }
}

/// Whether `entity` answers to `field`: a declared field, or one of the
/// [`UNIVERSAL_COLUMNS`] every record has.
fn declares(entity: &Entity, field: &str) -> bool {
    UNIVERSAL_COLUMNS.contains(&field) || entity.fields.iter().any(|f| f.key == field)
}

/// `(entity, field, role)` for every field a binding names, where `role` is
/// `watches` (the trigger's field), `reads` or `writes` (from the
/// primitive's config). Only the aggregator and field-mutator configs are
/// understood; another primitive contributes only its trigger field. A
/// field mutator's `entity.`-prefixed paths are read from the trigger's
/// entity.
fn referenced_fields(b: &Binding) -> Vec<(&str, &str, &'static str)> {
    let mut out = Vec::new();
    if let (Some(entity), Some(field)) = (b.trigger_entity.as_deref(), b.trigger_field.as_deref()) {
        out.push((entity, field, "watches"));
    }
    let c = &b.config;
    match b.primitive.as_str() {
        AGGREGATOR => {
            if let Some(source) = cfg_str(c, "source_entity") {
                for key in ["source_field", "parent_link_field"] {
                    if let Some(field) = cfg_str(c, key).filter(|f| !f.is_empty()) {
                        out.push((source, field, "reads"));
                    }
                }
            }
            if let (Some(parent), Some(field)) =
                (cfg_str(c, "parent_entity"), cfg_str(c, "target_field"))
            {
                out.push((parent, field, "writes"));
            }
        }
        FIELD_MUTATOR => {
            if let (Some(target), Some(field)) = (cfg_str(c, "target_entity"), cfg_str(c, "field"))
            {
                out.push((target, field, "writes"));
            }
            if let Some(entity) = b.trigger_entity.as_deref() {
                for key in ["target_lookup_path", "delta_source"] {
                    if let Some(field) = cfg_str(c, key).and_then(|p| p.strip_prefix("entity.")) {
                        out.push((entity, field, "reads"));
                    }
                }
            }
        }
        _ => {}
    }
    out
}

#[cfg(test)]
#[allow(clippy::indexing_slicing)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::input::Field;

    fn entity(name: &str, fields: &[&str]) -> Entity {
        Entity {
            name: name.to_owned(),
            fields: fields
                .iter()
                .map(|k| Field {
                    key: (*k).to_owned(),
                    field_type: "number".to_owned(),
                    ..Field::default()
                })
                .collect(),
            ..Entity::default()
        }
    }

    fn rollup_config() -> Value {
        json!({
            "source_entity": "cost_line", "parent_entity": "job",
            "parent_link_field": "job_id", "aggregate": "sum",
            "source_field": "amount", "target_field": "actual_labor",
            "where": { "==": [{ "var": "cost_type" }, "labor"] },
        })
    }

    fn agg(id: &str, kind: &str, field: Option<&str>) -> Binding {
        Binding {
            primitive: AGGREGATOR.to_owned(),
            trigger_kind: kind.to_owned(),
            binding_id: Some(id.to_owned()),
            trigger_entity: Some("cost_line".to_owned()),
            trigger_field: field.map(str::to_owned),
            config: rollup_config(),
            ..Binding::default()
        }
    }

    fn input(bindings: Vec<Binding>) -> RuleInput {
        let mut bindings = bindings;
        for (i, b) in bindings.iter_mut().enumerate() {
            b.index = i;
        }
        RuleInput {
            entities: vec![
                entity("cost_line", &["job_id", "amount", "cost_type"]),
                entity("job", &["actual_labor", "rework_count"]),
            ],
            bindings,
            ..RuleInput::default()
        }
    }

    fn run(rule: &dyn Rule, input: &RuleInput) -> Vec<Finding> {
        let mut out = Vec::new();
        rule.check(input, &mut out);
        out
    }

    fn complete() -> Vec<Binding> {
        vec![
            agg("rollup:job.actual_labor:create", "on_record_create", None),
            agg("rollup:job.actual_labor:delete", "on_record_delete", None),
            agg(
                "rollup:job.actual_labor:change.amount",
                "on_field_change",
                Some("amount"),
            ),
            agg(
                "rollup:job.actual_labor:change.cost_type",
                "on_field_change",
                Some("cost_type"),
            ),
        ]
    }

    #[test]
    fn a_complete_rollup_is_clean() {
        let input = input(complete());
        for rule in [
            &RollupMissingDelete as &dyn Rule,
            &RollupMissingFieldChange,
            &RollupConfigMismatch,
            &UnknownField,
        ] {
            assert!(run(rule, &input).is_empty(), "{}", rule.id());
        }
    }

    #[test]
    fn a_rollup_without_its_delete_trigger_is_flagged() {
        let mut bindings = complete();
        bindings.remove(1);
        let found = run(&RollupMissingDelete, &input(bindings));
        assert_eq!(found.len(), 1);
        assert!(
            found[0].message.contains("job.actual_labor"),
            "{}",
            found[0].message
        );
    }

    #[test]
    fn a_where_field_without_a_change_trigger_is_flagged() {
        let mut bindings = complete();
        bindings.remove(3);
        let found = run(&RollupMissingFieldChange, &input(bindings));
        assert_eq!(found.len(), 1);
        assert!(
            found[0].message.contains("cost_line.cost_type"),
            "{}",
            found[0].message
        );
    }

    #[test]
    fn logic_vars_reads_nested_and_defaulted_vars() {
        let mut out = BTreeSet::new();
        logic_vars(
            &json!({ "and": [
                { "==": [{ "var": "a" }, 1] },
                { "in": [{ "var": ["b.c", "x"] }, ["y"]] },
            ]}),
            &mut out,
        );
        assert_eq!(out.into_iter().collect::<Vec<_>>(), ["a", "b"]);
    }

    #[test]
    fn a_renamed_group_member_with_another_config_is_flagged() {
        let mut bindings = complete();
        bindings[2].config["aggregate"] = json!("max");
        let found = run(&RollupConfigMismatch, &input(bindings));
        assert_eq!(found.len(), 1);
        assert!(
            found[0].message.contains("change.amount"),
            "{}",
            found[0].message
        );
    }

    #[test]
    fn unknown_fields_are_flagged_and_undeclared_entities_skipped() {
        let mut bindings = complete();
        bindings[2].trigger_field = Some("amt".to_owned());
        bindings.push(Binding {
            primitive: FIELD_MUTATOR.to_owned(),
            trigger_kind: "on_transition".to_owned(),
            binding_id: Some("rework".to_owned()),
            trigger_entity: Some("job".to_owned()),
            config: json!({
                "target_entity": "job", "field": "rework_count",
                "target_lookup_path": "entity.self_id", "delta_source": "1", "delta_op": "add",
            }),
            ..Binding::default()
        });
        bindings.push(Binding {
            primitive: FIELD_MUTATOR.to_owned(),
            trigger_kind: "on_transition".to_owned(),
            trigger_entity: Some("job".to_owned()),
            config: json!({
                "target_entity": "costed_job", "field": "anything",
                "target_lookup_path": "entity.id", "delta_source": "1", "delta_op": "add",
            }),
            ..Binding::default()
        });
        let found = run(&UnknownField, &input(bindings));
        let messages: Vec<&str> = found.iter().map(|f| f.message.as_str()).collect();
        assert_eq!(found.len(), 2, "{messages:?}");
        assert!(
            messages[0].contains("watches cost_line.amt"),
            "{messages:?}"
        );
        assert!(messages[1].contains("reads job.self_id"), "{messages:?}");
    }

    // ── the fixture Studio's `missingTriggers` is pinned to ──────────────

    #[cfg(fastyoke_monorepo)]
    const TRIGGER_CASES: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../frontend/src/features/apps/studio/automations/__tests__/rollup-trigger-cases.generated.json"
    );

    #[cfg(fastyoke_monorepo)]
    fn trigger_cases() -> String {
        /// One case: the trigger kind, its `where`, and the expected (kind, field) pairs.
        type Case<'a> = (&'a str, Value, Vec<(String, Option<String>)>);
        let t = |kind: &str, field: Option<&str>| (kind.to_owned(), field.map(str::to_owned));
        let where_two = json!({ "and": [
            { "==": [{ "var": "cost_type" }, "labor"] },
            { ">": [{ "var": "hours" }, 0] },
        ]});
        let cases: Vec<Case<'_>> = vec![
            (
                "complete",
                rollup_config(),
                vec![
                    t("on_record_create", None),
                    t("on_record_delete", None),
                    t("on_field_change", Some("amount")),
                    t("on_field_change", Some("cost_type")),
                ],
            ),
            (
                "no-delete",
                rollup_config(),
                vec![
                    t("on_record_create", None),
                    t("on_field_change", Some("amount")),
                    t("on_field_change", Some("cost_type")),
                ],
            ),
            (
                "no-where-watch",
                rollup_config(),
                vec![
                    t("on_record_create", None),
                    t("on_record_delete", None),
                    t("on_field_change", Some("amount")),
                ],
            ),
            (
                "delete-only",
                rollup_config(),
                vec![t("on_record_delete", None)],
            ),
            (
                "count-no-field",
                json!({
                    "source_entity": "cost_line", "parent_entity": "job", "parent_link_field": "job_id",
                    "aggregate": "count", "target_field": "n",
                }),
                vec![t("on_record_create", None), t("on_record_delete", None)],
            ),
            (
                "nested-where",
                json!({
                    "source_entity": "cost_line", "parent_entity": "job", "parent_link_field": "job_id",
                    "aggregate": "sum", "source_field": "amount", "target_field": "x", "where": where_two,
                }),
                vec![
                    t("on_record_create", None),
                    t("on_field_change", Some("hours")),
                ],
            ),
        ];
        let out: Vec<Value> = cases
            .into_iter()
            .map(|(name, config, triggers)| {
                let bindings: Vec<Binding> = triggers
                    .iter()
                    .map(|(kind, field)| Binding {
                        primitive: AGGREGATOR.to_owned(),
                        trigger_kind: kind.clone(),
                        trigger_entity: Some("cost_line".to_owned()),
                        trigger_field: field.clone(),
                        config: config.clone(),
                        ..Binding::default()
                    })
                    .collect();
                let refs: Vec<&Binding> = bindings.iter().collect();
                let (delete, fields) = rollup_gaps(&refs);
                let wire: Vec<Value> = triggers
                    .iter()
                    .map(|(kind, field)| match field {
                        Some(f) => json!({ "kind": kind, "entity": "cost_line", "field": f }),
                        None => json!({ "kind": kind, "entity": "cost_line" }),
                    })
                    .collect();
                json!({ "name": name, "config": config, "triggers": wire,
                        "expect": { "delete": delete, "fields": fields } })
            })
            .collect();
        format!(
            "{}\n",
            serde_json::to_string_pretty(&out).unwrap_or_default()
        )
    }

    #[cfg(fastyoke_monorepo)]
    #[test]
    fn rollup_trigger_cases_are_current() {
        let committed = std::fs::read_to_string(TRIGGER_CASES).unwrap_or_default();
        assert!(
            committed == trigger_cases(),
            "rollup-trigger-cases.generated.json is stale; regenerate with `cargo test -p \
             fastyoke-rules rules::binding::tests::regenerate_rollup_trigger_cases -- --ignored`"
        );
    }

    #[cfg(fastyoke_monorepo)]
    #[test]
    #[ignore = "writes Studio's rollup trigger-coverage fixture; run on demand"]
    fn regenerate_rollup_trigger_cases() {
        assert!(std::fs::write(TRIGGER_CASES, trigger_cases()).is_ok());
    }
}
