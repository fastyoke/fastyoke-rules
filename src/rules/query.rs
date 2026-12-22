// SPDX-FileCopyrightText: 2026 FastYoke, Inc.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! `query/*` — declared queries and statement-shaped effects: what the
//! DAL's resolver and executor enforce at run time,
//! front-loaded over the compiled statements. The run-time checks stay as
//! the last line.

use std::collections::BTreeSet;

use serde_json::Value;

use super::{finding, Rule};
use crate::input::{Entity, RuleInput};
use crate::report::{Finding, Subject};

/// The columns every entity record carries besides its declared fields.
const UNIVERSAL_COLUMNS: &[&str] = &["id", "created_at", "updated_at", "state", "current_state"];

/// The engine's own tables, which a statement may read but never write
/// (`query/write-to-builtin`). Compared case-insensitively.
const BUILTIN_TABLES: &[&str] = &["jobs", "event_log", "fsm_schemas"];

/// A statement to check: a declared query, an inline page statement, or
/// a `DAL_EXEC` effect.
struct Statement<'a> {
    /// The JSON pointer of the statement in the document.
    path: String,
    /// What a finding on it is about: the query, or the transition that
    /// carries the effect. `None` for an inline page statement.
    subject: Option<Subject>,
    /// The compiled DAL statement, a one-key object such as `{"Select": …}`.
    stmt: &'a Value,
}

/// Every DAL statement in the document, in a fixed order: declared
/// queries, then inline page statements, then `DAL_EXEC` effect payloads.
fn statements(input: &RuleInput) -> Vec<Statement<'_>> {
    let mut out = Vec::new();
    for q in &input.queries {
        out.push(Statement {
            path: format!("/queries/{}/stmt", q.index),
            subject: Some(Subject::new("query", q.name.clone())),
            stmt: &q.stmt,
        });
    }
    for s in &input.inline_statements {
        out.push(Statement {
            path: s.path.clone(),
            subject: None,
            stmt: &s.stmt,
        });
    }
    for e in &input.effects {
        if e.action_type == "DAL_EXEC" {
            out.push(Statement {
                path: format!("{}/payload_template", e.path),
                subject: Some(Subject::new(
                    "transition",
                    format!("{}:{}", e.board, e.event),
                )),
                stmt: &e.payload,
            });
        }
    }
    out
}

/// The `(kind, body)` of a statement: `Select`, `Insert`, `Update`,
/// `Delete` or `FsmFire`.
fn stmt_kind(stmt: &Value) -> Option<(&str, &Value)> {
    let map = stmt.as_object()?;
    if map.len() != 1 {
        return None;
    }
    map.iter().next().map(|(k, v)| (k.as_str(), v))
}

/// The entity a statement reads or writes: `from`'s entity for a select
/// (built-ins yield `None`), `into`/`target` for a write, `entity` for a
/// fire.
fn primary_entity(kind: &str, body: &Value) -> Option<String> {
    match kind {
        "Select" => body
            .get("from")
            .and_then(|f| f.get("Entity"))
            .and_then(|e| e.get("name"))
            .and_then(Value::as_str)
            .map(str::to_owned),
        "Insert" => body
            .get("into")
            .and_then(|t| t.get("name"))
            .and_then(Value::as_str)
            .map(str::to_owned),
        "Update" | "Delete" => body
            .get("target")
            .and_then(|t| t.get("name"))
            .and_then(Value::as_str)
            .map(str::to_owned),
        "FsmFire" => body
            .get("entity")
            .and_then(Value::as_str)
            .map(str::to_owned),
        _ => None,
    }
}

/// Every `{"Col": {"source": 0, "path": {"TopLevel": f}}}` in `value`
/// with source 0, and the literal it is compared with when the column
/// sits in a binary comparison.
fn columns(value: &Value, out: &mut Vec<(String, Option<Value>)>) {
    match value {
        Value::Object(map) => {
            if let Some(binop) = map.get("BinOp").and_then(Value::as_array) {
                if let [operator, l, r] = binop.as_slice() {
                    let col = top_level_col(l).or_else(|| top_level_col(r));
                    let lit = literal_of(l).or_else(|| literal_of(r));
                    if let Some(c) = col {
                        let op = operator.as_str().unwrap_or("");
                        let comparison = matches!(op, "Eq" | "Ne" | "Lt" | "Le" | "Gt" | "Ge");
                        out.push((c, if comparison { lit } else { None }));
                    }
                    for v in binop {
                        // Nested logic (`And`/`Or` of comparisons).
                        if v.get("BinOp").is_some() || v.get("UnaryOp").is_some() {
                            columns(v, out);
                        }
                    }
                    return;
                }
            }
            if let Some(c) = top_level_col(value) {
                out.push((c, None));
                return;
            }
            for (k, v) in map {
                // Do not descend into subqueries: they have their own scope.
                if k == "InSubquery" || k == "ExistsSubquery" || k == "Subquery" {
                    continue;
                }
                columns(v, out);
            }
        }
        Value::Array(items) => items.iter().for_each(|v| columns(v, out)),
        _ => {}
    }
}

/// The field name when `v` is a top-level column of the statement's own
/// row (`source` 0), as `{"Col": {"source": 0, "path": {"TopLevel": f}}}`.
/// A column of a joined source or a nested path yields `None`.
fn top_level_col(v: &Value) -> Option<String> {
    let col = v.get("Col")?;
    if col.get("source").and_then(Value::as_u64) != Some(0) {
        return None;
    }
    col.get("path")?
        .get("TopLevel")?
        .as_str()
        .map(str::to_owned)
}

/// The value inside a `{"Literal": …}` expression, or `None` when `v` is
/// not a literal.
fn literal_of(v: &Value) -> Option<Value> {
    v.get("Literal").cloned()
}

/// The keys an insert or update writes.
fn written_keys(kind: &str, body: &Value) -> Vec<String> {
    match kind {
        "Insert" => body
            .get("rows")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_array)
            .flatten()
            .filter_map(|pair| pair.get(0).and_then(Value::as_str))
            .map(str::to_owned)
            .collect(),
        "Update" => body
            .get("set")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|pair| pair.get(0).and_then(Value::as_str))
            .map(str::to_owned)
            .collect(),
        _ => Vec::new(),
    }
}

/// The declared field `key` of `entity`. Universal columns are not
/// declared fields, so they yield `None` here.
fn declared_field<'a>(entity: &'a Entity, key: &str) -> Option<&'a crate::input::Field> {
    entity.fields.iter().find(|f| f.key == key)
}

/// A statement naming an entity the document does not declare.
#[derive(Debug)]
pub struct UnknownEntity;
impl Rule for UnknownEntity {
    fn id(&self) -> &'static str {
        "query/unknown-entity"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        let known = input.known_entities();
        if known.is_empty() {
            return;
        }
        for s in statements(input) {
            let Some((kind, body)) = stmt_kind(s.stmt) else {
                continue;
            };
            let Some(entity) = primary_entity(kind, body) else {
                continue;
            };
            if !known.iter().any(|k| k == &entity) {
                out.push(finding(
                    self,
                    s.path.clone(),
                    s.subject.clone(),
                    format!("'{entity}' is not an entity this app declares"),
                ));
            }
        }
    }
}

/// A field the entity does not declare.
#[derive(Debug)]
pub struct UnknownField;
impl Rule for UnknownField {
    fn id(&self) -> &'static str {
        "query/unknown-field"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for s in statements(input) {
            let Some((kind, body)) = stmt_kind(s.stmt) else {
                continue;
            };
            let Some(entity_name) = primary_entity(kind, body) else {
                continue;
            };
            let Some(entity) = input.entity(&entity_name) else {
                continue;
            };
            if entity.fields.is_empty() {
                continue;
            }
            let mut names: BTreeSet<String> = BTreeSet::new();
            let mut cols = Vec::new();
            for key in [
                "filter",
                "having",
                "projections",
                "group_by",
                "order",
                "where",
            ] {
                if let Some(v) = body.get(key) {
                    columns(v, &mut cols);
                }
            }
            names.extend(cols.into_iter().map(|(c, _)| c));
            names.extend(written_keys(kind, body));
            for name in names {
                if UNIVERSAL_COLUMNS.contains(&name.as_str())
                    || declared_field(entity, &name).is_some()
                {
                    continue;
                }
                let suggestions: Vec<&str> = entity.fields.iter().map(|f| f.key.as_str()).collect();
                out.push(finding(
                    self,
                    s.path.clone(),
                    s.subject.clone(),
                    format!(
                        "'{name}' is not a field of '{entity_name}' (declared: {})",
                        suggestions.join(", ")
                    ),
                ));
            }
        }
    }
}

/// The DAL value kind of a literal, and whether it fits a field type.
fn literal_fits(lit: &Value, field_type: &str) -> bool {
    let kind = lit
        .as_object()
        .and_then(|m| m.keys().next())
        .map(String::as_str)
        .or_else(|| lit.as_str().map(|_| "Null"))
        .unwrap_or("");
    match field_type {
        "text" | "longtext" | "enum" | "relationship" | "file" | "date" | "datetime" => {
            matches!(kind, "String" | "Null" | "Timestamp")
        }
        "number" | "money" => matches!(kind, "Integer" | "Float" | "Null"),
        "boolean" => matches!(kind, "Boolean" | "Null"),
        _ => true,
    }
}

/// A literal compared or assigned against a field of another type.
#[derive(Debug)]
pub struct TypeMismatch;
impl Rule for TypeMismatch {
    fn id(&self) -> &'static str {
        "query/type-mismatch"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for s in statements(input) {
            let Some((kind, body)) = stmt_kind(s.stmt) else {
                continue;
            };
            let Some(entity_name) = primary_entity(kind, body) else {
                continue;
            };
            let Some(entity) = input.entity(&entity_name) else {
                continue;
            };
            let mut cols = Vec::new();
            for key in ["filter", "having", "where"] {
                if let Some(v) = body.get(key) {
                    columns(v, &mut cols);
                }
            }
            for (col, lit) in cols {
                let (Some(lit), Some(field)) = (lit, declared_field(entity, &col)) else {
                    continue;
                };
                if !literal_fits(&lit, &field.field_type) {
                    out.push(finding(
                        self,
                        s.path.clone(),
                        s.subject.clone(),
                        format!(
                            "'{}.{col}' is a {} field; the compared literal is {lit}",
                            entity_name, field.field_type
                        ),
                    ));
                }
            }
        }
    }
}

/// A write to a built-in table.
#[derive(Debug)]
pub struct WriteToBuiltin;
impl Rule for WriteToBuiltin {
    fn id(&self) -> &'static str {
        "query/write-to-builtin"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for s in statements(input) {
            let Some((kind, body)) = stmt_kind(s.stmt) else {
                continue;
            };
            if !matches!(kind, "Insert" | "Update" | "Delete") {
                continue;
            }
            let Some(entity) = primary_entity(kind, body) else {
                continue;
            };
            if BUILTIN_TABLES.contains(&entity.to_ascii_lowercase().as_str()) {
                out.push(finding(
                    self,
                    s.path.clone(),
                    s.subject.clone(),
                    format!("'{entity}' is a built-in table; writes go to entities"),
                ));
            }
        }
    }
}

/// An update or delete on a ledger.
#[derive(Debug)]
pub struct LedgerMutation;
impl Rule for LedgerMutation {
    fn id(&self) -> &'static str {
        "query/ledger-mutation"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for s in statements(input) {
            let Some((kind, body)) = stmt_kind(s.stmt) else {
                continue;
            };
            if !matches!(kind, "Update" | "Delete") {
                continue;
            }
            let Some(entity) = primary_entity(kind, body) else {
                continue;
            };
            if input
                .entity(&entity)
                .is_some_and(|e| e.kind.as_deref() == Some("ledger"))
            {
                out.push(finding(
                    self,
                    s.path.clone(),
                    s.subject.clone(),
                    format!("'{entity}' is a ledger; its rows are appended, never changed"),
                ));
            }
        }
    }
}

/// An update or delete with no `where`.
#[derive(Debug)]
pub struct UnboundedWrite;
impl Rule for UnboundedWrite {
    fn id(&self) -> &'static str {
        "query/unbounded-write"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for s in statements(input) {
            let Some((kind, body)) = stmt_kind(s.stmt) else {
                continue;
            };
            if !matches!(kind, "Update" | "Delete") {
                continue;
            }
            if body.get("filter").is_none_or(Value::is_null) {
                out.push(finding(
                    self,
                    s.path.clone(),
                    s.subject.clone(),
                    format!(
                        "{} without a where touches every row",
                        kind.to_ascii_lowercase()
                    ),
                ));
            }
        }
    }
}

/// A list-position query with no `limit`.
#[derive(Debug)]
pub struct UnboundedSelect;
impl Rule for UnboundedSelect {
    fn id(&self) -> &'static str {
        "query/unbounded-select"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for q in &input.queries {
            let unlimited = q
                .stmt
                .get("Select")
                .is_some_and(|s| s.get("limit").is_none_or(Value::is_null));
            if !unlimited {
                continue;
            }
            for u in &q.uses {
                if matches!(
                    u.position.as_str(),
                    "entity_list" | "entity_related_list" | "each"
                ) {
                    out.push(finding(
                        self,
                        u.path.clone(),
                        Some(Subject::new("query", q.name.clone())),
                        format!("query '{}' feeds a list with no limit", q.name),
                    ));
                }
            }
        }
        // The source an `each` element iterates is a list position too.
        for s in &input.inline_statements {
            let unlimited = s.position == "each"
                && s.stmt
                    .get("Select")
                    .is_some_and(|b| b.get("limit").is_none_or(Value::is_null));
            if unlimited {
                out.push(finding(
                    self,
                    s.path.clone(),
                    None,
                    "an `each` with no limit iterates every row the server returns".to_owned(),
                ));
            }
        }
    }
}

/// A parameter with no binding, or a binding with no parameter.
#[derive(Debug)]
pub struct ParamUnbound;
impl Rule for ParamUnbound {
    fn id(&self) -> &'static str {
        "query/param-unbound"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for q in &input.queries {
            for u in &q.uses {
                let bound: BTreeSet<&str> = u
                    .args
                    .as_object()
                    .map(|m| m.keys().map(String::as_str).collect())
                    .unwrap_or_default();
                for (name, _) in &q.params {
                    if !bound.contains(name.as_str()) {
                        out.push(finding(
                            self,
                            format!("{}/config/args", u.path),
                            Some(Subject::new("query", q.name.clone())),
                            format!(
                                "query '{}' needs '{name}', which the block does not pass",
                                q.name
                            ),
                        ));
                    }
                }
                for name in bound {
                    if !q.params.iter().any(|(p, _)| p == name) {
                        out.push(finding(
                            self,
                            format!("{}/config/args/{name}", u.path),
                            Some(Subject::new("query", q.name.clone())),
                            format!("query '{}' declares no parameter '{name}'", q.name),
                        ));
                    }
                }
            }
        }
    }
}

/// A built-in source read from a page position.
#[derive(Debug)]
pub struct BuiltinInPagePosition;
impl Rule for BuiltinInPagePosition {
    fn id(&self) -> &'static str {
        "query/builtin-in-page-position"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        let reads_builtin = |stmt: &Value| {
            stmt.get("Select")
                .and_then(|s| s.get("from"))
                .is_some_and(|f| f.get("BuiltIn").is_some())
        };
        for q in &input.queries {
            if !reads_builtin(&q.stmt) {
                continue;
            }
            for u in &q.uses {
                out.push(finding(
                    self,
                    u.path.clone(),
                    Some(Subject::new("query", q.name.clone())),
                    format!("query '{}' reads a built-in table from a page", q.name),
                ));
            }
        }
        for s in &input.inline_statements {
            if reads_builtin(&s.stmt) {
                out.push(finding(
                    self,
                    s.path.clone(),
                    None,
                    format!("the {} reads a built-in table from a page", s.position),
                ));
            }
        }
    }
}

/// A `dal { … }` literal the `select` sugar could express.
#[derive(Debug)]
pub struct PreferSelect;
impl Rule for PreferSelect {
    fn id(&self) -> &'static str {
        "query/prefer-select"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for q in &input.queries {
            if !q.literal {
                continue;
            }
            let Some(select) = q.stmt.get("Select") else {
                continue;
            };
            let plain = select
                .get("joins")
                .and_then(Value::as_array)
                .is_some_and(Vec::is_empty)
                && !select
                    .get("projections")
                    .and_then(Value::as_array)
                    .is_some_and(|p| p.iter().any(|x| x.get("Computed").is_some()))
                && select
                    .get("from")
                    .is_some_and(|f| f.get("Subquery").is_none());
            if plain {
                out.push(finding(
                    self,
                    format!("/queries/{}", q.index),
                    Some(Subject::new("query", q.name.clone())),
                    format!("query '{}' could be written as select …", q.name),
                ));
            }
        }
    }
}
