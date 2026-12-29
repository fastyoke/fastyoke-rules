// SPDX-FileCopyrightText: 2026 FastYoke, Inc.
// SPDX-License-Identifier: Apache-2.0

//! `effect/*` — scripts, grants, browser positions, action types and the
//! `infer` model-call action.
//!
//! The grant scan looks for member accesses on the `db` global in the
//! script text; it is a heuristic, so `script-grant-unused` is a warning
//! and `script-grant-missing` fires only on a direct `db.` use with no
//! grant at all.

use serde_json::Value;

use super::{finding, Rule};
use crate::input::{RuleInput, Tier};
use crate::report::{Finding, Subject};
use crate::KNOWN_ACTION_TYPES;

/// Whether a script's text touches the `db` global at all (a plain `db.`
/// substring). Textual, so a comment or string containing `db.` counts.
fn uses_db(source: &str) -> bool {
    source.contains("db.")
}

/// Whether a script uses the `db` global in a way the `read` grant covers:
/// a `db.` access, or `db` passed or destructured as a value
/// (`const { from } = db`, `save(db)`). A mention inside a string literal
/// does not count.
fn reads_db(source: &str) -> bool {
    uses_db(source) || value_names(source).contains(&"db")
}

/// Whether a script's text opens a `db.transaction(` or calls `.insert(`,
/// `.update(` or `.delete(` on a `db` query builder: the uses the `write`
/// grant covers. Textual, like [`uses_db`]. A write call counts when its
/// receiver chain starts at `db` (`db.from("Note").where(…).insert(…)`,
/// across lines too) or at a name assigned from such a chain
/// (`const q = db.from("Note"); q.insert(…)`), so `map.delete(k)` on a
/// local `Map` does not.
///
/// When the script hands `db`, or a builder taken from it, to a function
/// (`save(db.from("Note"))`, `save(q)`, `run({ db })`), a write whose chain
/// starts at a function parameter counts too, since the text cannot tell
/// which parameter received the builder. That leans toward "used", the safe
/// side for a warning. Destructured and container-held builders count
/// through [`db_bound_names`].
fn uses_write(source: &str) -> bool {
    if source.contains("db.transaction(") {
        return true;
    }
    let mut roots = vec!["db"];
    if db_escapes(source, &db_bound_names(source, &roots)) {
        roots.extend(parameter_names(source));
    }
    let bound = db_bound_names(source, &roots);
    let roots = &roots;
    [".insert(", ".update(", ".delete("].iter().any(|method| {
        source.match_indices(method).any(|(at, _)| {
            chain_root(source, at)
                .is_some_and(|root| roots.contains(&root) || bound.contains(&root))
        })
    })
}

/// The byte at `i`, if any.
fn byte_at(b: &[u8], i: usize) -> Option<u8> {
    b.get(i).copied()
}

/// Whether `c` can be part of a JavaScript identifier. Every non-ASCII
/// byte counts, so identifier boundaries fall on ASCII bytes and slicing
/// at them stays on a `char` boundary.
fn is_ident_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c == b'$' || c >= 0x80
}

/// The index just past the whitespace that ends before `i`.
fn skip_ws_back(b: &[u8], mut i: usize) -> usize {
    while i > 0 && byte_at(b, i - 1).is_some_and(|c| c.is_ascii_whitespace()) {
        i -= 1;
    }
    i
}

/// The start of the identifier that ends at `i` (`i` itself when none does).
fn ident_start(b: &[u8], mut i: usize) -> usize {
    while i > 0 && byte_at(b, i - 1).is_some_and(is_ident_byte) {
        i -= 1;
    }
    i
}

/// The index of the opening bracket matching the `)` or `]` at `i - 1`,
/// skipping string literals inside. `None` when it is unbalanced.
fn skip_group_back(b: &[u8], i: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut k = i;
    while k > 0 {
        k -= 1;
        let c = byte_at(b, k)?;
        match c {
            b')' | b']' | b'}' => depth += 1,
            b'(' | b'[' | b'{' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(k);
                }
            }
            b'"' | b'\'' | b'`' => {
                // Back to the opening quote, past escaped ones.
                loop {
                    if k == 0 {
                        return None;
                    }
                    k -= 1;
                    if byte_at(b, k) == Some(c) && (k == 0 || byte_at(b, k - 1) != Some(b'\\')) {
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    None
}

/// The first identifier of the member/call chain whose `.` sits at `dot`:
/// `db` for `db.from("x").where(…).delete(`, line breaks between links
/// included, and `seen` for `seen.delete(`. `None` when the chain starts at
/// something other than a name (a literal, a parenthesized expression).
fn chain_root(source: &str, dot: usize) -> Option<&str> {
    let b = source.as_bytes();
    let mut end = dot;
    loop {
        let mut i = end;
        if i > 0 && byte_at(b, i - 1) == Some(b'?') {
            i -= 1;
        }
        i = skip_ws_back(b, i);
        while i > 0 && matches!(byte_at(b, i - 1), Some(b')' | b']')) {
            i = skip_ws_back(b, skip_group_back(b, i)?);
        }
        let start = ident_start(b, i);
        if start == i {
            return None;
        }
        let before = skip_ws_back(b, start);
        if before > 0 && byte_at(b, before - 1) == Some(b'.') {
            end = before - 1;
            continue;
        }
        return source.get(start..i);
    }
}

/// The names a script binds to a value built from one of `roots`, directly
/// or through another such name, so a write on them counts in
/// [`uses_write`]. A plain assignment binds its name
/// (`const q = db.from("x"); let r = q.where(…)`), a destructuring binds
/// every name in its pattern (`const { from } = db`,
/// `const [a, b] = [db.from("A"), db.from("B")]`), and an object or array
/// holding one binds its own name (`const store = { db }`). The right side
/// counts when any name in it, other than a property after a `.`, is bound.
fn db_bound_names<'s>(source: &'s str, roots: &[&str]) -> Vec<&'s str> {
    let b = source.as_bytes();
    let mut assignments: Vec<(Vec<&str>, Vec<&str>)> = Vec::new();
    for (at, _) in source.match_indices('=') {
        let prev = if at > 0 { byte_at(b, at - 1) } else { None };
        let next = byte_at(b, at + 1);
        if matches!(prev, Some(b'=' | b'!' | b'<' | b'>')) || matches!(next, Some(b'=' | b'>')) {
            continue;
        }
        let lhs_end = skip_ws_back(b, at);
        let lhs: Vec<&str> = if matches!(byte_at(b, lhs_end.saturating_sub(1)), Some(b'}' | b']')) {
            // A destructuring pattern: every name in it.
            let Some(open) = skip_group_back(b, lhs_end) else {
                continue;
            };
            source
                .get(open..lhs_end)
                .map(identifiers)
                .unwrap_or_default()
        } else {
            let lhs_start = ident_start(b, lhs_end);
            if lhs_start == lhs_end || (lhs_start > 0 && byte_at(b, lhs_start - 1) == Some(b'.')) {
                continue;
            }
            source.get(lhs_start..lhs_end).into_iter().collect()
        };
        let rhs_end = expression_end(b, at + 1);
        let rhs: Vec<&str> = source
            .get(at + 1..rhs_end)
            .map(value_names)
            .unwrap_or_default();
        if !lhs.is_empty() && !rhs.is_empty() {
            assignments.push((lhs, rhs));
        }
    }
    let mut bound: Vec<&str> = Vec::new();
    loop {
        let before = bound.len();
        for (lhs, rhs) in &assignments {
            if rhs.iter().any(|r| roots.contains(r) || bound.contains(r)) {
                for name in lhs {
                    if !bound.contains(name) {
                        bound.push(name);
                    }
                }
            }
        }
        if bound.len() == before {
            return bound;
        }
    }
}

/// The index where the expression starting at `from` ends: the first `;`,
/// `,` or closing bracket outside any group, or a line break not followed
/// by a `.` continuing a chain. String literals are skipped.
fn expression_end(b: &[u8], from: usize) -> usize {
    let mut depth = 0usize;
    let mut k = from;
    while let Some(c) = byte_at(b, k) {
        match c {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => match depth.checked_sub(1) {
                Some(d) => depth = d,
                None => return k,
            },
            b';' | b',' if depth == 0 => return k,
            b'\n' if depth == 0 => {
                let mut n = k + 1;
                while byte_at(b, n).is_some_and(|c| c.is_ascii_whitespace()) {
                    n += 1;
                }
                if !matches!(byte_at(b, n), Some(b'.' | b'?')) {
                    return k;
                }
            }
            b'"' | b'\'' | b'`' => loop {
                k += 1;
                match byte_at(b, k) {
                    None => return k,
                    Some(b'\\') => k += 1,
                    Some(q) if q == c => break,
                    Some(_) => {}
                }
            },
            _ => {}
        }
        k += 1;
    }
    k
}

/// Every identifier in `text`, in order, without repeats; digits never
/// start one.
fn identifiers(text: &str) -> Vec<&str> {
    words(text, false)
}

/// The identifiers in an expression that name values: not a property after
/// `.` and not inside a string literal.
fn value_names(text: &str) -> Vec<&str> {
    words(text, true)
}

/// The identifiers in `text`. With `values_only`, a property name after
/// `.` and the contents of string literals are skipped.
fn words(text: &str, values_only: bool) -> Vec<&str> {
    let tb = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(c) = byte_at(tb, i) {
        if values_only && matches!(c, b'"' | b'\'' | b'`') {
            i += 1;
            while let Some(d) = byte_at(tb, i) {
                i += 1;
                if d == b'\\' {
                    i += 1;
                } else if d == c {
                    break;
                }
            }
        } else if is_ident_byte(c) && !c.is_ascii_digit() {
            let from = i;
            while byte_at(tb, i).is_some_and(is_ident_byte) {
                i += 1;
            }
            let after_dot =
                from > 0 && byte_at(tb, skip_ws_back(tb, from).saturating_sub(1)) == Some(b'.');
            if let Some(word) = text.get(from..i) {
                if !(out.contains(&word) || values_only && after_dot) {
                    out.push(word);
                }
            }
        } else {
            i += 1;
        }
    }
    out
}

/// Whether the script passes `db`, or a name in `bound`, on as a value: as a
/// call argument, an array element or an object property
/// (`save(db.from("x"))`, `save(q)`, `run({ db })`), rather than only
/// calling methods on it where it stands.
fn db_escapes(source: &str, bound: &[&str]) -> bool {
    let b = source.as_bytes();
    std::iter::once("db")
        .chain(bound.iter().copied())
        .any(|name| {
            source.match_indices(name).any(|(at, _)| {
                let end = at + name.len();
                let whole = (at == 0 || !byte_at(b, at - 1).is_some_and(is_ident_byte))
                    && !byte_at(b, end).is_some_and(is_ident_byte);
                let before = skip_ws_back(b, at);
                whole
                    && before > 0
                    && matches!(
                        byte_at(b, before - 1),
                        Some(b'(' | b',' | b'[' | b'{' | b':')
                    )
            })
        })
}

/// The index just past the `(` group that opens at `open`, skipping string
/// literals inside. `None` when it is unbalanced.
fn skip_group_forward(b: &[u8], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut k = open;
    while let Some(c) = byte_at(b, k) {
        match c {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(k + 1);
                }
            }
            b'"' | b'\'' | b'`' => loop {
                k += 1;
                match byte_at(b, k)? {
                    b'\\' => k += 1,
                    q if q == c => break,
                    _ => {}
                }
            },
            _ => {}
        }
        k += 1;
    }
    None
}

/// Every name a function in the script declares as a parameter: those of
/// `function f(a, b)`, `(a, { b }) =>`, `a =>`, `catch (e)` and method
/// shorthand `save(a) {`, destructured names included.
fn parameter_names(source: &str) -> Vec<&str> {
    const NOT_FUNCTIONS: [&str; 5] = ["if", "for", "while", "switch", "with"];
    let b = source.as_bytes();
    let mut names = Vec::new();
    let mut lists: Vec<(usize, usize)> = Vec::new();
    for (open, _) in source.match_indices('(') {
        let Some(close) = skip_group_forward(b, open) else {
            continue;
        };
        let mut after = close;
        while byte_at(b, after).is_some_and(|c| c.is_ascii_whitespace()) {
            after += 1;
        }
        let arrow = source.get(after..).is_some_and(|t| t.starts_with("=>"));
        let body = byte_at(b, after) == Some(b'{');
        let name_end = skip_ws_back(b, open);
        let name = source
            .get(ident_start(b, name_end)..name_end)
            .unwrap_or_default();
        if arrow || (body && !NOT_FUNCTIONS.contains(&name)) {
            lists.push((open + 1, close - 1));
        }
    }
    // `a => …`: a single bare parameter.
    for (at, _) in source.match_indices("=>") {
        let end = skip_ws_back(b, at);
        let start = ident_start(b, end);
        if start < end && byte_at(b, end.saturating_sub(1)) != Some(b')') {
            lists.push((start, end));
        }
    }
    for (start, end) in lists {
        for word in source.get(start..end).map(identifiers).unwrap_or_default() {
            if !names.contains(&word) {
                names.push(word);
            }
        }
    }
    names
}

/// Whether a script's text fires a workflow event (`fsm.fire(`), the use
/// the `fsm` grant covers.
fn uses_fsm(source: &str) -> bool {
    source.contains("fsm.fire(")
}

/// `db.` in a script with no grant.
#[derive(Debug)]
pub struct ScriptGrantMissing;
impl Rule for ScriptGrantMissing {
    fn id(&self) -> &'static str {
        "effect/script-grant-missing"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for script in input.scripts.iter().filter(|s| !s.is_component) {
            let Some(source) = &script.source else {
                continue;
            };
            if script.grants.is_empty() && uses_db(source) {
                out.push(finding(
                    self,
                    format!("/scripts/{}", script.index),
                    Some(Subject::new("script", script.name.clone())),
                    format!(
                        "script '{}' uses db. without a `using db` grant",
                        script.name
                    ),
                ));
            }
        }
    }
}

/// A grant the script never uses.
#[derive(Debug)]
pub struct ScriptGrantUnused;
impl Rule for ScriptGrantUnused {
    fn id(&self) -> &'static str {
        "effect/script-grant-unused"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for script in input.scripts.iter().filter(|s| !s.is_component) {
            let Some(source) = &script.source else {
                continue;
            };
            for grant in &script.grants {
                let used = match grant.as_str() {
                    "read" => reads_db(source),
                    "write" => uses_write(source),
                    "fsm" => uses_fsm(source),
                    _ => true,
                };
                if !used {
                    out.push(finding(
                        self,
                        format!("/scripts/{}/grants", script.index),
                        Some(Subject::new("script", script.name.clone())),
                        format!(
                            "script '{}' declares `{grant}` but never uses it",
                            script.name
                        ),
                    ));
                }
            }
        }
    }
}

/// A grant above the tenant's tier.
#[derive(Debug)]
pub struct ScriptGrantTier;
impl Rule for ScriptGrantTier {
    fn id(&self) -> &'static str {
        "effect/script-grant-tier"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        let Some(tier) = input.tier else { return };
        for script in input.scripts.iter().filter(|s| !s.is_component) {
            for grant in &script.grants {
                let needed = match grant.as_str() {
                    "read" => Tier::Pro,
                    "write" | "fsm" => Tier::Team,
                    _ => continue,
                };
                if tier < needed {
                    out.push(finding(
                        self,
                        format!("/scripts/{}/grants", script.index),
                        Some(Subject::new("script", script.name.clone())),
                        format!(
                            "script '{}': the `{grant}` grant needs the {needed:?} tier",
                            script.name
                        ),
                    ));
                }
            }
        }
    }
}

/// Whether `value` contains, at any depth, a construct that ranges over a
/// set of records: a `related_count` / `related_sum` aggregate, a named
/// `query`, or an inline DAL `Select`. The browser only has the one record
/// in front of it, so such a construct cannot be evaluated there.
fn is_set_level(value: &Value) -> bool {
    match value {
        Value::Object(map) => {
            let kind = map.get("kind").and_then(Value::as_str);
            matches!(kind, Some("related_count" | "related_sum" | "related_all"))
                || map.contains_key("query")
                || map.contains_key("Select")
                || map.values().any(is_set_level)
        }
        Value::Array(items) => items.iter().any(is_set_level),
        _ => false,
    }
}

/// A set-level construct where the browser evaluates.
#[derive(Debug)]
pub struct SetExpressionInBrowserPosition;
impl Rule for SetExpressionInBrowserPosition {
    fn id(&self) -> &'static str {
        "effect/set-expression-in-browser-position"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for p in &input.browser_positions {
            if is_set_level(&p.value) {
                out.push(finding(
                    self,
                    p.path.clone(),
                    None,
                    "a set-level expression sits in a browser-evaluated position",
                ));
            }
        }
    }
}

/// A `do transition` with a payload.
#[derive(Debug)]
pub struct FireWithPayload;
impl Rule for FireWithPayload {
    fn id(&self) -> &'static str {
        "effect/fire-with-payload"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for e in &input.effects {
            if e.action_type != "DAL_EXEC" {
                continue;
            }
            let Some(fire) = e.payload.get("FsmFire") else {
                continue;
            };
            let empty = match fire.get("payload") {
                None | Some(Value::Null) => true,
                Some(Value::Object(m)) => m.is_empty(),
                Some(_) => false,
            };
            if !empty {
                out.push(finding(
                    self,
                    format!("{}/payload_template/FsmFire/payload", e.path),
                    Some(Subject::new(
                        "transition",
                        format!("{}:{}", e.board, e.event),
                    )),
                    "a transition effect carries a payload the engine cannot take",
                ));
            }
        }
    }
}

/// An effect where only a predicate may run.
#[derive(Debug)]
pub struct TransitionInGuard;
impl Rule for TransitionInGuard {
    fn id(&self) -> &'static str {
        "effect/transition-in-guard"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for board in &input.boards {
            for t in &board.transitions {
                let Some(guard) = &t.guard else { continue };
                let carries_effect =
                    guard.get("actions").is_some() || guard.to_string().contains("\"DAL_EXEC\"");
                if carries_effect {
                    out.push(finding(
                        self,
                        format!("{}/transitions/{}/guard", board.path(), t.index),
                        Some(Subject::new(
                            "transition",
                            format!("{}:{}", board.entity, t.event),
                        )),
                        format!("the guard of '{}' carries an effect", t.event),
                    ));
                }
            }
        }
    }
}

/// An action type the engine does not know.
#[derive(Debug)]
pub struct UnknownVerb;
impl Rule for UnknownVerb {
    fn id(&self) -> &'static str {
        "effect/unknown-verb"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for e in &input.effects {
            if !KNOWN_ACTION_TYPES.contains(&e.action_type.as_str()) {
                out.push(finding(
                    self,
                    format!("{}/action_type", e.path),
                    Some(Subject::new(
                        "transition",
                        format!("{}:{}", e.board, e.event),
                    )),
                    format!("action type '{}' is not one the engine runs", e.action_type),
                ));
            }
        }
    }
}

/// The field types an `infer` action's output schema may use: the ones a
/// model's structured output can fill directly. References, computed
/// fields and files are absent because a model cannot produce them.
const INFER_TYPES: &[&str] = &[
    "text", "longtext", "number", "money", "boolean", "date", "datetime", "enum", "json",
    "sequence",
];

/// The finding subject for an `infer` action: its transition, as
/// `board:event`.
fn infer_subject(board: &str, event: &str) -> Subject {
    Subject::new("transition", format!("{board}:{event}"))
}

/// The declared field `key` of entity `entity`, or `None` when either is
/// not declared.
fn field_of<'a>(input: &'a RuleInput, entity: &str, key: &str) -> Option<&'a crate::input::Field> {
    input
        .entities
        .iter()
        .find(|item| item.name == entity)
        .and_then(|item| item.fields.iter().find(|field| field.key == key))
}

/// The entries of an `infer` payload's `schema` array (each a
/// `{ name, type, options? }` object). Empty when there is no array.
fn schema_fields(payload: &Value) -> Vec<&Value> {
    payload
        .get("schema")
        .and_then(Value::as_array)
        .map(|items| items.iter().collect())
        .unwrap_or_default()
}

/// The string entries of an array of field names (an `infer` payload's
/// `from` or `into`), skipping non-strings. Empty for `None` or a
/// non-array.
fn names_of(value: Option<&Value>) -> Vec<&str> {
    value
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default()
}

/// A schema field uses a type a model may not return (`ref`, `computed`, `file`).
#[derive(Debug)]
pub struct InferSchemaType;
impl Rule for InferSchemaType {
    fn id(&self) -> &'static str {
        "effect/infer-schema-type"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for effect in input.effects.iter().filter(|e| e.action_type == "INFER") {
            for field in schema_fields(&effect.payload) {
                let kind = field.get("type").and_then(Value::as_str).unwrap_or("");
                if INFER_TYPES.contains(&kind) {
                    continue;
                }
                let name = field.get("name").and_then(Value::as_str).unwrap_or("field");
                out.push(finding(
                    self,
                    format!("{}/payload_template/schema", effect.path),
                    Some(infer_subject(&effect.board, &effect.event)),
                    format!(
                        "schema field `{name}` has type `{kind}`, which a model call cannot return"
                    ),
                ));
            }
        }
    }
}

/// `into` and `from` name fields of this entity, and each `into` field
/// accepts the schema field's type.
#[derive(Debug)]
pub struct InferInto;
impl Rule for InferInto {
    fn id(&self) -> &'static str {
        "effect/infer-into"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for effect in input.effects.iter().filter(|e| e.action_type == "INFER") {
            if input
                .entities
                .iter()
                .all(|entity| entity.name != effect.board)
            {
                continue;
            }
            for name in names_of(effect.payload.get("from")) {
                if field_of(input, &effect.board, name).is_none() {
                    out.push(finding(
                        self,
                        format!("{}/payload_template/from", effect.path),
                        Some(infer_subject(&effect.board, &effect.event)),
                        format!("`{name}` is not a field of {}", effect.board),
                    ));
                }
            }
            let declared: Vec<(&str, &str, &[Value])> = schema_fields(&effect.payload)
                .iter()
                .filter_map(|field| {
                    let name = field.get("name")?.as_str()?;
                    let kind = field.get("type")?.as_str()?;
                    let options = match field.get("options").and_then(Value::as_array) {
                        Some(items) => items.as_slice(),
                        None => &[],
                    };
                    Some((name, kind, options))
                })
                .collect();
            for name in names_of(effect.payload.get("into")) {
                let Some(field) = field_of(input, &effect.board, name) else {
                    out.push(finding(
                        self,
                        format!("{}/payload_template/into", effect.path),
                        Some(infer_subject(&effect.board, &effect.event)),
                        format!("`{name}` is not a field of {}", effect.board),
                    ));
                    continue;
                };
                let Some((_, kind, options)) = declared.iter().find(|(n, _, _)| *n == name) else {
                    out.push(finding(
                        self,
                        format!("{}/payload_template/into", effect.path),
                        Some(infer_subject(&effect.board, &effect.event)),
                        format!("`{name}` is not a field of the infer schema"),
                    ));
                    continue;
                };
                if !into_accepts(field, kind, options) {
                    out.push(finding(
                        self,
                        format!("{}/payload_template/into", effect.path),
                        Some(infer_subject(&effect.board, &effect.event)),
                        format!(
                            "field `{name}` is {} and does not accept schema type `{kind}`",
                            field.field_type
                        ),
                    ));
                }
            }
        }
    }
}

/// Whether entity `field` can store a model output of schema type `kind`.
/// The types must match exactly, except that a `longtext` field takes
/// `text`; an `enum` field additionally needs every schema option among
/// its own options (a non-string option never matches).
fn into_accepts(field: &crate::input::Field, kind: &str, options: &[Value]) -> bool {
    if field.field_type == "longtext" && kind == "text" {
        return true;
    }
    if field.field_type != kind {
        return false;
    }
    if kind != "enum" {
        return true;
    }
    options.iter().all(|option| {
        option
            .as_str()
            .is_some_and(|word| field.options.iter().any(|have| have == word))
    })
}

/// An infer action with no positive timeout.
#[derive(Debug)]
pub struct InferTimeout;
impl Rule for InferTimeout {
    fn id(&self) -> &'static str {
        "effect/infer-timeout"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for effect in input.effects.iter().filter(|e| e.action_type == "INFER") {
            let secs = effect
                .payload
                .get("timeout_secs")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            if secs == 0 {
                out.push(finding(
                    self,
                    format!("{}/payload_template/timeout_secs", effect.path),
                    Some(infer_subject(&effect.board, &effect.event)),
                    format!(
                        "transition '{}' calls a model with no timeout",
                        effect.event
                    ),
                ));
            }
        }
    }
}

/// A `from` field marked `pii` would leave the tenant.
#[derive(Debug)]
pub struct InferOverPii;
impl Rule for InferOverPii {
    fn id(&self) -> &'static str {
        "effect/infer-over-pii"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for effect in input.effects.iter().filter(|e| e.action_type == "INFER") {
            for name in names_of(effect.payload.get("from")) {
                let marked = field_of(input, &effect.board, name).is_some_and(|field| field.is_pii);
                if marked {
                    out.push(finding(
                        self,
                        format!("{}/payload_template/from", effect.path),
                        Some(infer_subject(&effect.board, &effect.event)),
                        format!("`{name}` is pii and cannot be sent to a model"),
                    ));
                }
            }
        }
    }
}

/// A hosted model call on a tenant that is not entitled to one.
#[derive(Debug)]
pub struct InferRequiresEe;
impl Rule for InferRequiresEe {
    fn id(&self) -> &'static str {
        "effect/infer-requires-ee"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        if input.infer_entitled {
            return;
        }
        for effect in input.effects.iter().filter(|e| e.action_type == "INFER") {
            out.push(finding(
                self,
                effect.path.clone(),
                Some(infer_subject(&effect.board, &effect.event)),
                format!(
                    "transition '{}' calls a hosted model, which this tenant is not entitled to",
                    effect.event
                ),
            ));
        }
    }
}
