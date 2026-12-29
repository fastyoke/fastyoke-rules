// SPDX-FileCopyrightText: 2026 FastYoke, Inc.
// SPDX-License-Identifier: Apache-2.0

//! `playbook/*` — a Playbook overlay (`catalog { kind playbook }`). Every
//! rule returns early on any other document, under every profile.

use serde_json::Value;

use super::{finding, Rule};
use crate::input::{Board, RuleInput, Transition};
use crate::report::{Finding, Subject};

/// The run board's six stages (Yoke Kits spec §8.1).
pub const RUN_STAGES: &[&str] = &[
    "Scoping",
    "Planning",
    "Executing",
    "Verifying",
    "Closing",
    "Closed",
];

/// The run board's forward transitions, each of which must be gated.
pub const GATED_EVENTS: &[&str] = &[
    "confirm_scope",
    "start_execution",
    "start_verification",
    "start_closing",
    "close",
];

/// The guard kinds that read other records.
const RELATED_KINDS: &[&str] = &["related_count", "related_sum", "related_all"];

/// Whether the listing is a Playbook overlay.
fn is_playbook(input: &RuleInput) -> bool {
    input.catalog_kind.as_deref() == Some("playbook")
}

/// The guard's kind, when it reads other records.
fn related_kind(guard: &Value) -> Option<&str> {
    guard
        .get("kind")
        .and_then(Value::as_str)
        .filter(|k| RELATED_KINDS.contains(k))
}

/// The finding subject for one transition: `<entity>:<event>`.
#[allow(clippy::unnecessary_wraps)]
fn transition_subject(board: &Board, t: &Transition) -> Option<Subject> {
    Some(Subject::new(
        "transition",
        format!("{}:{}", board.entity, t.event),
    ))
}

/// The JSON pointer of one transition.
fn transition_path(board: &Board, t: &Transition) -> String {
    format!("{}/transitions/{}", board.path(), t.index)
}

/// Whether the board's states are exactly the six run stages.
fn is_six_stage(b: &Board) -> bool {
    let mut names = b.state_names();
    names.sort();
    let mut stages: Vec<String> = RUN_STAGES.iter().map(|s| (*s).to_owned()).collect();
    stages.sort();
    names == stages
}

/// A run board with the author's own stages: a `<slug>_run` entity whose
/// workflow has at least three states, one initial and one terminal.
fn is_custom_run_board(b: &Board) -> bool {
    b.entity.ends_with("_run")
        && b.states.len() >= 3
        && b.states.iter().filter(|s| s.initial).count() == 1
        && b.states.iter().filter(|s| s.terminal).count() == 1
}

/// The run board: the board whose states are exactly the six stages or,
/// failing that, a `<slug>_run` board with its own stages (Workbench WB-S2).
#[must_use]
pub fn run_board(input: &RuleInput) -> Option<&Board> {
    input
        .boards
        .iter()
        .find(|b| is_six_stage(b))
        .or_else(|| input.boards.iter().find(|b| is_custom_run_board(b)))
}

// ── the DAL shapes a scoped clause is made of ───────────────────────────

/// The value under `tag`, when it is the object's only key.
fn sole<'a>(v: &'a Value, tag: &str) -> Option<&'a Value> {
    let map = v.as_object()?;
    if map.len() == 1 {
        map.get(tag)
    } else {
        None
    }
}

/// The name of a top-level column expression.
fn column(v: &Value) -> Option<&str> {
    let col = sole(v, "Col")?;
    col.get("path")?.get("TopLevel")?.as_str()
}

/// The name of a parameter expression.
fn param(v: &Value) -> Option<&str> {
    sole(v, "Param")?.as_str()
}

/// The top-level `And` conjuncts of a DAL expression.
fn conjuncts(v: &Value) -> Vec<&Value> {
    if let Some(Value::Array(parts)) = sole(v, "BinOp") {
        if let [Value::String(op), lhs, rhs] = parts.as_slice() {
            if op == "And" {
                let mut out = conjuncts(lhs);
                out.extend(conjuncts(rhs));
                return out;
            }
        }
    }
    vec![v]
}

/// `Eq(a, b)` as its two operands.
fn equality(v: &Value) -> Option<(&Value, &Value)> {
    let Value::Array(parts) = sole(v, "BinOp")? else {
        return None;
    };
    match parts.as_slice() {
        [Value::String(op), lhs, rhs] if op == "Eq" => Some((lhs, rhs)),
        _ => None,
    }
}

/// `playbook_run_id == this`, either order.
fn run_scoped(v: &Value) -> bool {
    equality(v).is_some_and(|(a, b)| {
        let one_way =
            |c: &Value, p: &Value| column(c) == Some("playbook_run_id") && param(p) == Some("this");
        one_way(a, b) || one_way(b, a)
    })
}

/// `<column> == this` or `<column> == this.<field>`, either order.
fn bound_from_this(v: &Value) -> bool {
    equality(v).is_some_and(|(a, b)| {
        let one_way = |c: &Value, p: &Value| {
            column(c).is_some()
                && param(p).is_some_and(|name| name == "this" || name.starts_with("this."))
        };
        one_way(a, b) || one_way(b, a)
    })
}

/// `<column> in (select … where <run-scoped>)`.
fn scoped_subquery(v: &Value) -> bool {
    let Some(Value::Array(parts)) = sole(v, "InSubquery") else {
        return false;
    };
    let [col, select] = parts.as_slice() else {
        return false;
    };
    // The subquery's column is a bare `ColumnRef` (`{ path, source }`),
    // not an expression; accept the expression form too.
    let bare = col.get("path").and_then(|p| p.get("TopLevel")).is_some();
    (bare || column(col).is_some())
        && select
            .get("filter")
            .is_some_and(|f| conjuncts(f).into_iter().any(run_scoped))
}

/// A clause counts only this run's records.
fn clause_scoped(builtin: bool, filter: &Value) -> bool {
    conjuncts(filter).into_iter().any(|c| {
        scoped_subquery(c)
            || if builtin {
                bound_from_this(c)
            } else {
                run_scoped(c)
            }
    })
}

/// The `(label, builtin, where)` of each clause of a related guard.
fn clauses(guard: &Value) -> Vec<(String, bool, &Value)> {
    let null = &Value::Null;
    if guard.get("kind").and_then(Value::as_str) == Some("related_all") {
        guard
            .get("clauses")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|c| {
                let label = c
                    .get("label")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned();
                let builtin = c.get("source").and_then(|s| s.get("builtin")).is_some();
                (label, builtin, c.get("where").unwrap_or(null))
            })
            .collect()
    } else {
        let label = guard
            .get("entity")
            .and_then(Value::as_str)
            .map(|e| format!("the {e} condition"))
            .unwrap_or_default();
        vec![(label, false, guard.get("where").unwrap_or(null))]
    }
}

/// A Playbook gate clause that doesn't count only this run's records.
#[derive(Debug)]
pub struct GateUnscoped;
impl Rule for GateUnscoped {
    fn id(&self) -> &'static str {
        "playbook/gate-unscoped"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        if !is_playbook(input) {
            return;
        }
        for board in &input.boards {
            for t in &board.transitions {
                let Some(guard) = t.guard.as_ref().filter(|g| related_kind(g).is_some()) else {
                    continue;
                };
                for (label, builtin, filter) in clauses(guard) {
                    if !clause_scoped(builtin, filter) {
                        out.push(finding(
                            self,
                            format!("{}/guard", transition_path(board, t)),
                            transition_subject(board, t),
                            format!(
                                "'{label}' on '{}' transition '{}': a Playbook gate must count only this run's records: add `playbook_run_id == this` (or, over a built-in, a column bound from `this`)",
                                board.entity, t.event
                            ),
                        ));
                    }
                }
            }
        }
    }
}

/// A Playbook without a run board, or a forward stage without a
/// related-record gate.
#[derive(Debug)]
pub struct StageUngated;

impl StageUngated {
    /// A board with its own stages, declared in order: every forward move
    /// (to a later state) carries a related-record gate, and every state but
    /// the first is entered by one.
    fn check_custom(&self, board: &Board, out: &mut Vec<Finding>) {
        let names = board.state_names();
        let pos = |s: &str| names.iter().position(|n| n == s);
        for name in names.iter().skip(1) {
            let entered = board.transitions.iter().any(|t| {
                &t.to == name && matches!((pos(&t.from), pos(&t.to)), (Some(f), Some(to)) if to > f)
            });
            if !entered {
                out.push(finding(
                    self,
                    board.path(),
                    Some(Subject::new("board", board.entity.clone())),
                    format!(
                        "no forward transition on the run board '{}' enters '{name}'",
                        board.entity
                    ),
                ));
            }
        }
        for t in &board.transitions {
            let forward = matches!((pos(&t.from), pos(&t.to)), (Some(f), Some(to)) if to > f);
            if forward && t.guard.as_ref().and_then(related_kind).is_none() {
                out.push(finding(
                    self,
                    transition_path(board, t),
                    transition_subject(board, t),
                    format!(
                        "'{}' on the run board '{}' has no gate: add a `when` over this run's records",
                        t.event, board.entity
                    ),
                ));
            }
        }
    }
}
impl Rule for StageUngated {
    fn id(&self) -> &'static str {
        "playbook/stage-ungated"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        if !is_playbook(input) {
            return;
        }
        let Some(board) = run_board(input) else {
            out.push(finding(
                self,
                "",
                None,
                "a Playbook needs a run board: the six stages (Scoping, Planning, Executing, Verifying, Closing, Closed), or its own stages on its `<slug>_run` entity",
            ));
            return;
        };
        // A six-stage board authored in the Workbench names its moves itself
        // (`to_planning`, …). Only a board using the first-party move names
        // is held to them; any other is checked like custom stages.
        let first_party_names = board
            .transitions
            .iter()
            .any(|t| GATED_EVENTS.contains(&t.event.as_str()));
        if !is_six_stage(board) || !first_party_names {
            self.check_custom(board, out);
            return;
        }
        for event in GATED_EVENTS {
            let mut edges = board
                .transitions
                .iter()
                .filter(|t| t.event == *event)
                .peekable();
            if edges.peek().is_none() {
                out.push(finding(
                    self,
                    board.path(),
                    Some(Subject::new("board", board.entity.clone())),
                    format!(
                        "the run board '{}' has no '{event}' transition",
                        board.entity
                    ),
                ));
                continue;
            }
            for t in edges {
                if t.guard.as_ref().and_then(related_kind).is_none() {
                    out.push(finding(
                        self,
                        transition_path(board, t),
                        transition_subject(board, t),
                        format!(
                            "'{event}' on the run board '{}' has no gate: add a `when` over this run's records",
                            board.entity
                        ),
                    ));
                }
            }
        }
    }
}
