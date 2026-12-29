// SPDX-FileCopyrightText: 2026 FastYoke, Inc.
// SPDX-License-Identifier: Apache-2.0

//! `fsm/*` — one board, any dialect.
//!
//! These rules read the normalized [`Board`]s, so they apply equally to a
//! compiled Yoke document and to a bare FSM schema built by
//! [`crate::input::from_schema_json`]. Reachability questions go through the
//! shared [`Reachability`] walk.

use std::collections::BTreeSet;

use serde_json::Value;

use super::{finding, Rule};
use crate::input::{Board, RuleInput, Transition};
use crate::reach::Reachability;
use crate::report::{declarable_state_name, Finding, Subject, Suggestion};
use crate::KNOWN_JSONLOGIC_OPERATORS;

/// The most states one board may declare.
pub const MAX_STATES: usize = 50;

/// The action types an `sla` block may enqueue.
pub const SLA_ALLOWED_ACTION_TYPES: &[&str] = &[
    "WEBHOOK",
    "UPDATE_ENTITY",
    "BATCH_SPAWN",
    "ALGORITHM_EXECUTE",
    "WASM_EXECUTE",
];

// The finding constructor takes an `Option<Subject>`; these helpers hand
// one back ready to pass straight through.
#[allow(clippy::unnecessary_wraps)]
/// The finding subject for state `state` of `board`, as `entity:state`.
fn state_subject(board: &Board, state: &str) -> Option<Subject> {
    Some(Subject::new("state", format!("{}:{state}", board.entity)))
}

/// The finding subject for transition `t`, as `entity:event`. Every row
/// of a multi-source event shares one subject.
#[allow(clippy::unnecessary_wraps)]
fn transition_subject(board: &Board, t: &Transition) -> Option<Subject> {
    Some(Subject::new(
        "transition",
        format!("{}:{}", board.entity, t.event),
    ))
}

/// The JSON pointer of transition `t`, under its board's
/// [`Board::path`].
fn transition_path(board: &Board, t: &Transition) -> String {
    format!("{}/transitions/{}", board.path(), t.index)
}

/// Whether `s` is ASCII `PascalCase`: an uppercase first letter, then only
/// letters and digits. The empty string is not.
fn is_pascal_case(s: &str) -> bool {
    let mut chars = s.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_uppercase())
        && chars.all(|c| c.is_ascii_alphanumeric())
}

/// Whether `s` is ASCII `snake_case`: a lowercase first letter, then only
/// lowercase letters, digits and underscores. The empty string is not.
fn is_snake_case(s: &str) -> bool {
    let mut chars = s.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// A state named `Cancelled`, declared or targeted.
#[derive(Debug)]
pub struct CancelledState;
impl Rule for CancelledState {
    fn id(&self) -> &'static str {
        "fsm/cancelled-state"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for board in &input.boards {
            for state in &board.states {
                if state.name == "Cancelled" {
                    out.push(finding(
                        self,
                        state.path.clone(),
                        state_subject(board, &state.name),
                        format!(
                            "board '{}' declares the reserved state 'Cancelled'",
                            board.entity
                        ),
                    ));
                }
            }
            for t in &board.transitions {
                if t.to == "Cancelled" && !board.states.iter().any(|s| s.name == "Cancelled") {
                    out.push(finding(
                        self,
                        format!("{}/to", transition_path(board, t)),
                        transition_subject(board, t),
                        format!(
                            "transition '{}' targets the reserved state 'Cancelled'",
                            t.event
                        ),
                    ));
                }
            }
        }
    }
}

/// State names are `PascalCase`.
#[derive(Debug)]
pub struct NonPascalState;
impl Rule for NonPascalState {
    fn id(&self) -> &'static str {
        "fsm/non-pascal-state"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for board in &input.boards {
            for state in &board.states {
                if !is_pascal_case(&state.name) {
                    out.push(finding(
                        self,
                        state.path.clone(),
                        state_subject(board, &state.name),
                        format!("state name '{}' is not PascalCase", state.name),
                    ));
                }
            }
        }
    }
}

/// Exactly one initial state.
#[derive(Debug)]
pub struct InitialStateCount;
impl Rule for InitialStateCount {
    fn id(&self) -> &'static str {
        "fsm/initial-state-count"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for board in &input.boards {
            let n = board.states.iter().filter(|s| s.initial).count();
            if n != 1 {
                out.push(finding(
                    self,
                    format!("{}/states", board.path()),
                    Some(Subject::new("board", board.entity.clone())),
                    format!(
                        "board '{}' must declare exactly one initial state (found {n})",
                        board.entity
                    ),
                ));
            }
        }
    }
}

/// `from` and `to` name declared states.
#[derive(Debug)]
pub struct UnknownState;
impl Rule for UnknownState {
    fn id(&self) -> &'static str {
        "fsm/unknown-state"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for board in &input.boards {
            let names: BTreeSet<&str> = board.states.iter().map(|s| s.name.as_str()).collect();
            for t in &board.transitions {
                for (key, state) in [("from", &t.from), ("to", &t.to)] {
                    if !names.contains(state.as_str()) {
                        let mut found = finding(
                            self,
                            format!("{}/{key}", transition_path(board, t)),
                            transition_subject(board, t),
                            format!(
                                "transition '{}' references unknown state '{state}' on board '{}'",
                                t.event, board.entity
                            ),
                        );
                        // Declaring the name is mechanical. Renaming it to an
                        // existing state would pick a meaning, and `Cancelled`
                        // or a non-PascalCase token would fail the next rule.
                        if declarable_state_name(state) {
                            found.suggestion =
                                Some(Suggestion::declare_state(&board.entity, state));
                        }
                        out.push(found);
                    }
                }
            }
        }
    }
}

/// A declared state that is neither initial nor named by any transition.
#[derive(Debug)]
pub struct OrphanState;
impl Rule for OrphanState {
    fn id(&self) -> &'static str {
        "fsm/orphan-state"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for board in &input.boards {
            let reach = Reachability::new(&board.state_names(), board.initial(), &board.edges());
            for state in &board.states {
                if !reach.is_referenced(&state.name) {
                    let mut found = finding(
                        self,
                        state.path.clone(),
                        state_subject(board, &state.name),
                        format!(
                            "state '{}' on board '{}' is neither initial nor named by any transition",
                            state.name, board.entity
                        ),
                    );
                    // Connecting it would invent an event. Dropping it does
                    // not: the rule only fires when no transition names it
                    // and it is not initial, which is `DeleteState`'s precondition.
                    found.suggestion = Some(Suggestion::drop_state(&board.entity, &state.name));
                    out.push(found);
                }
            }
        }
    }
}

/// A referenced state forward edges never reach.
///
/// No suggestion. Reaching it means adding a transition, which invents an
/// event, and dropping it means deleting a transition that names it.
#[derive(Debug)]
pub struct UnreachableState;
impl Rule for UnreachableState {
    fn id(&self) -> &'static str {
        "fsm/unreachable-state"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for board in &input.boards {
            let reach = Reachability::new(&board.state_names(), board.initial(), &board.edges());
            if reach.initial().is_none() {
                continue;
            }
            for state in &board.states {
                if reach.is_referenced(&state.name) && !reach.is_reachable(&state.name) {
                    out.push(finding(
                        self,
                        state.path.clone(),
                        state_subject(board, &state.name),
                        format!(
                            "state '{}' on board '{}' is not reachable from the initial state",
                            state.name, board.entity
                        ),
                    ));
                }
            }
        }
    }
}

/// `(from, event)` is unique.
#[derive(Debug)]
pub struct DuplicateTransition;
impl Rule for DuplicateTransition {
    fn id(&self) -> &'static str {
        "fsm/duplicate-transition"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for board in &input.boards {
            let mut seen: BTreeSet<(&str, &str)> = BTreeSet::new();
            for t in &board.transitions {
                if !seen.insert((t.from.as_str(), t.event.as_str())) {
                    out.push(finding(
                        self,
                        transition_path(board, t),
                        transition_subject(board, t),
                        format!(
                            "transition '{}' from '{}' is declared twice on board '{}'",
                            t.event, t.from, board.entity
                        ),
                    ));
                }
            }
        }
    }
}

/// A terminal state with an outgoing transition.
///
/// No suggestion. Dropping the transition and un-declaring the terminal
/// are both meanings the finding does not choose.
#[derive(Debug)]
pub struct TerminalHasExit;
impl Rule for TerminalHasExit {
    fn id(&self) -> &'static str {
        "fsm/terminal-has-exit"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for board in &input.boards {
            for t in &board.transitions {
                let from_terminal = board.states.iter().any(|s| s.terminal && s.name == t.from);
                if from_terminal && t.from != t.to {
                    out.push(finding(
                        self,
                        transition_path(board, t),
                        transition_subject(board, t),
                        format!(
                            "terminal state '{}' on board '{}' has an outgoing transition '{}'",
                            t.from, board.entity, t.event
                        ),
                    ));
                }
            }
        }
    }
}

/// A non-terminal, non-initial state with no way out.
///
/// No suggestion. Declaring it terminal and adding a way out are both
/// meanings the finding does not choose.
#[derive(Debug)]
pub struct DeadEndState;
impl Rule for DeadEndState {
    fn id(&self) -> &'static str {
        "fsm/dead-end-state"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for board in &input.boards {
            let reach = Reachability::new(&board.state_names(), board.initial(), &board.edges());
            for state in &board.states {
                if !state.terminal && !state.initial && !reach.exits(&state.name) {
                    out.push(finding(
                        self,
                        state.path.clone(),
                        state_subject(board, &state.name),
                        format!(
                            "state '{}' on board '{}' has no outgoing transition and is not terminal",
                            state.name, board.entity
                        ),
                    ));
                }
            }
        }
    }
}

/// No terminal state at all.
#[derive(Debug)]
pub struct NoTerminal;
impl Rule for NoTerminal {
    fn id(&self) -> &'static str {
        "fsm/no-terminal"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for board in &input.boards {
            if board.states.len() > 1 && !board.states.iter().any(|s| s.terminal) {
                out.push(finding(
                    self,
                    format!("{}/terminal_states", board.path()),
                    Some(Subject::new("board", board.entity.clone())),
                    format!("board '{}' declares no terminal state", board.entity),
                ));
            }
        }
    }
}

/// The body of a compiled guard: the object minus its `kind` tag for a
/// `json_logic` guard; `None` for a related-record guard (checked apart).
fn jsonlogic_body(guard: &Value) -> Option<Value> {
    match guard {
        Value::Object(map) => match map.get("kind").and_then(Value::as_str) {
            Some("json_logic") => {
                let mut body = map.clone();
                body.remove("kind");
                Some(Value::Object(body))
            }
            Some("related_count" | "related_sum" | "related_all") => None,
            _ => Some(guard.clone()),
        },
        other => Some(other.clone()),
    }
}

/// The first unknown operator in a `JSONLogic` value.
fn unknown_operator(value: &Value) -> Option<String> {
    match value {
        Value::Array(items) => items.iter().find_map(unknown_operator),
        Value::Object(map) if map.len() == 1 => map.iter().next().and_then(|(k, v)| {
            if KNOWN_JSONLOGIC_OPERATORS.contains(&k.as_str()) {
                unknown_operator(v)
            } else {
                Some(k.clone())
            }
        }),
        _ => None,
    }
}

/// The most clauses a `related_all` guard may carry (the engine's
/// `MAX_RELATED_CLAUSES`; this crate doesn't depend on the engine).
const MAX_RELATED_CLAUSES: usize = 8;

/// A related comparison's problem: an unknown operator or a non-numeric `n`.
fn comparison_problem(v: &Value) -> Option<String> {
    let op = v.get("op").and_then(Value::as_str).unwrap_or("");
    if !["==", "!=", "<", "<=", ">", ">="].contains(&op) {
        Some(format!("unknown comparison '{op}'"))
    } else if !v.get("n").is_some_and(Value::is_number) {
        Some("n is not a number".to_owned())
    } else {
        None
    }
}

/// A `related_all` guard's problem: a clause count outside 1 to 8, a clause
/// without a label, or a clause whose comparison is malformed.
fn related_all_problem(guard: &Value) -> Option<String> {
    let Some(clauses) = guard.get("clauses").and_then(Value::as_array) else {
        return Some("related_all has no clauses".to_owned());
    };
    if clauses.is_empty() || clauses.len() > MAX_RELATED_CLAUSES {
        return Some(format!(
            "related_all takes 1 to {MAX_RELATED_CLAUSES} clauses"
        ));
    }
    clauses.iter().enumerate().find_map(|(i, c)| {
        let label = c.get("label").and_then(Value::as_str).unwrap_or("").trim();
        if label.is_empty() {
            Some(format!("clause {} has no label", i + 1))
        } else {
            comparison_problem(c).map(|p| format!("clause {}: {p}", i + 1))
        }
    })
}

/// A guard that is not an object, or uses an unknown operator.
#[derive(Debug)]
pub struct MalformedGuard;
impl Rule for MalformedGuard {
    fn id(&self) -> &'static str {
        "fsm/malformed-guard"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for board in &input.boards {
            for t in &board.transitions {
                let Some(guard) = &t.guard else { continue };
                let path = format!("{}/guard", transition_path(board, t));
                let detail = if !guard.is_object() {
                    Some("the guard is not an object".to_owned())
                } else if let Some(body) = jsonlogic_body(guard) {
                    unknown_operator(&body).map(|op| format!("unknown operator '{op}'"))
                } else {
                    // A related-record guard: a known operator, a numeric
                    // `n` (on each clause of a `related_all`), and a
                    // JSONLogic remainder.
                    let comparison =
                        if guard.get("kind").and_then(Value::as_str) == Some("related_all") {
                            related_all_problem(guard)
                        } else {
                            comparison_problem(guard)
                        };
                    comparison.or_else(|| {
                        guard
                            .get("remainder")
                            .and_then(unknown_operator)
                            .map(|op| format!("unknown operator '{op}' in the remainder"))
                    })
                };
                if let Some(detail) = detail {
                    out.push(finding(
                        self,
                        path,
                        transition_subject(board, t),
                        format!(
                            "malformed guard on board '{}' transition '{}': {detail}",
                            board.entity, t.event
                        ),
                    ));
                }
            }
        }
    }
}

/// A self-loop with no guard.
#[derive(Debug)]
pub struct UnboundedSelfLoop;
impl Rule for UnboundedSelfLoop {
    fn id(&self) -> &'static str {
        "fsm/unbounded-self-loop"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for board in &input.boards {
            for t in &board.transitions {
                if t.from != t.to || t.guard.is_some() {
                    continue;
                }
                let scheduled = input.bindings.iter().any(|b| {
                    b.trigger_kind == "on_schedule"
                        && b.fires_event.as_deref() == Some(t.event.as_str())
                        && b.board.as_deref().is_none_or(|bd| bd == board.entity)
                });
                let mut f = finding(
                    self,
                    transition_path(board, t),
                    transition_subject(board, t),
                    format!(
                        "self-loop '{}' on board '{}' has no guard; auto-firing may flood event_log",
                        t.event, board.entity
                    ),
                );
                if !t.actions.is_empty() || scheduled {
                    f.severity = crate::report::Severity::Error;
                    f.message.push_str(if scheduled {
                        " (a scheduler binding fires it)"
                    } else {
                        " (it carries actions)"
                    });
                }
                out.push(f);
            }
        }
    }
}

/// A name on `guarantee` that the workflow does not declare.
#[derive(Debug)]
pub struct GuaranteeUnknown;
impl Rule for GuaranteeUnknown {
    fn id(&self) -> &'static str {
        "fsm/guarantee-unknown"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for board in &input.boards {
            if board.guarantee.is_empty() {
                continue;
            }
            let names: BTreeSet<&str> = board.states.iter().map(|s| s.name.as_str()).collect();
            for (i, state) in board.guarantee.iter().enumerate() {
                if names.contains(state.as_str()) {
                    continue;
                }
                let mut found = finding(
                    self,
                    format!("{}/guarantee/{i}", board.path()),
                    Some(Subject::new("board", board.entity.clone())),
                    format!(
                        "guarantee on '{}' names '{state}', which is not a state",
                        board.entity
                    ),
                );
                if declarable_state_name(state) {
                    found.suggestion = Some(Suggestion::declare_state(&board.entity, state));
                }
                out.push(found);
            }
        }
    }
}

/// The guarantee does not start at the initial state.
#[derive(Debug)]
pub struct GuaranteeInitial;
impl Rule for GuaranteeInitial {
    fn id(&self) -> &'static str {
        "fsm/guarantee-initial"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for board in &input.boards {
            let (Some(first), Some(initial)) = (board.guarantee.first(), board.initial()) else {
                continue;
            };
            if first == initial {
                continue;
            }
            out.push(finding(
                self,
                format!("{}/guarantee", board.path()),
                Some(Subject::new("board", board.entity.clone())),
                format!(
                    "guarantee on '{}' starts at '{first}', not the initial state '{initial}'",
                    board.entity
                ),
            ));
        }
    }
}

/// The guarantee does not end on a terminal state.
#[derive(Debug)]
pub struct GuaranteeTerminal;
impl Rule for GuaranteeTerminal {
    fn id(&self) -> &'static str {
        "fsm/guarantee-terminal"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for board in &input.boards {
            let Some(last) = board.guarantee.last() else {
                continue;
            };
            if board.states.iter().any(|s| s.terminal && s.name == *last) {
                continue;
            }
            out.push(finding(
                self,
                format!("{}/guarantee", board.path()),
                Some(Subject::new("board", board.entity.clone())),
                format!(
                    "guarantee on '{}' ends at '{last}', which is not terminal",
                    board.entity
                ),
            ));
        }
    }
}

/// A consecutive guarantee pair has no transition.
#[derive(Debug)]
pub struct GuaranteeGap;
impl Rule for GuaranteeGap {
    fn id(&self) -> &'static str {
        "fsm/guarantee-gap"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for board in &input.boards {
            let mut names = board.guarantee.iter();
            let mut prev = names.next();
            let mut step = 0usize;
            while let (Some(from), Some(to)) = (prev, names.next()) {
                let covered = board
                    .transitions
                    .iter()
                    .any(|t| t.from == *from && t.to == *to);
                if !covered {
                    let event = gap_event(board, from, to);
                    let mut found = finding(
                        self,
                        format!("{}/guarantee/{step}", board.path()),
                        Some(Subject::new("board", board.entity.clone())),
                        format!(
                            "guarantee on '{}' has no transition from '{from}' to '{to}'",
                            board.entity
                        ),
                    );
                    found.suggestion = Some(Suggestion::insert_transition(
                        &board.entity,
                        &event,
                        from,
                        to,
                    ));
                    out.push(found);
                }
                step += 1;
                prev = Some(to);
            }
        }
    }
}

/// A transition jumps forward along the guarantee.
#[derive(Debug)]
pub struct GuaranteeSkip;
impl Rule for GuaranteeSkip {
    fn id(&self) -> &'static str {
        "fsm/guarantee-skip"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for board in &input.boards {
            if board.guarantee.is_empty() {
                continue;
            }
            for t in &board.transitions {
                if t.aside || t.from == t.to {
                    continue;
                }
                let (Some(from_i), Some(to_i)) = (
                    spine_at(&board.guarantee, &t.from),
                    spine_at(&board.guarantee, &t.to),
                ) else {
                    continue;
                };
                if to_i <= from_i.saturating_add(1) {
                    continue;
                }
                let mut found = finding(
                    self,
                    transition_path(board, t),
                    transition_subject(board, t),
                    format!(
                        "transition '{}' on '{}' jumps the guarantee from {} to {}",
                        t.event, board.entity, t.from, t.to
                    ),
                );
                if let Some(next) = uniform_next(board, &t.event) {
                    found.suggestion = Some(Suggestion::retarget(
                        &board.entity,
                        &t.event,
                        next,
                        format!("the guarantee step after {} is {next}", t.from),
                    ));
                }
                out.push(found);
            }
        }
    }
}

/// A transition moves backward along the guarantee. `aside` is the
/// escape; deleting the edge is the other meaning, so there is no
/// suggestion.
#[derive(Debug)]
pub struct GuaranteeBack;
impl Rule for GuaranteeBack {
    fn id(&self) -> &'static str {
        "fsm/guarantee-back"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for board in &input.boards {
            if board.guarantee.is_empty() {
                continue;
            }
            for t in &board.transitions {
                if t.aside || t.from == t.to {
                    continue;
                }
                let (Some(from_i), Some(to_i)) = (
                    spine_at(&board.guarantee, &t.from),
                    spine_at(&board.guarantee, &t.to),
                ) else {
                    continue;
                };
                if to_i >= from_i {
                    continue;
                }
                out.push(finding(
                    self,
                    transition_path(board, t),
                    transition_subject(board, t),
                    format!(
                        "transition '{}' on '{}' moves backward along the guarantee from {} to {}",
                        t.event, board.entity, t.from, t.to
                    ),
                ));
            }
        }
    }
}

/// An edge that leaves the spine or returns to it, and is not marked
/// `aside`. A self-loop is not such an edge.
#[derive(Debug)]
pub struct GuaranteeAside;
impl Rule for GuaranteeAside {
    fn id(&self) -> &'static str {
        "fsm/guarantee-aside"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for board in &input.boards {
            if board.guarantee.is_empty() {
                continue;
            }
            for t in &board.transitions {
                if t.aside || t.from == t.to || is_spine_step(board, t) {
                    continue;
                }
                if spine_at(&board.guarantee, &t.from).is_some()
                    && spine_at(&board.guarantee, &t.to).is_some()
                {
                    continue;
                }
                let mut found = finding(
                    self,
                    transition_path(board, t),
                    transition_subject(board, t),
                    format!(
                        "transition '{}' on '{}' leaves the guarantee or returns to it without aside",
                        t.event, board.entity
                    ),
                );
                if board
                    .transitions
                    .iter()
                    .filter(|row| row.event == t.event)
                    .all(|row| !row.aside)
                {
                    found.suggestion = Some(Suggestion::mark_aside(&board.entity, &t.event));
                }
                out.push(found);
            }
        }
    }
}

/// A non-terminal state from which no terminal is reachable. Fires only
/// when a guarantee is present, so a board without one keeps today's
/// `fsm/dead-end-state` warning and the shipped-asset baseline.
#[derive(Debug)]
pub struct NoPathToTerminal;
impl Rule for NoPathToTerminal {
    fn id(&self) -> &'static str {
        "fsm/no-path-to-terminal"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for board in &input.boards {
            if board.guarantee.is_empty() {
                continue;
            }
            let reach = Reachability::new(&board.state_names(), board.initial(), &board.edges());
            let goals: BTreeSet<String> = board
                .states
                .iter()
                .filter(|s| s.terminal)
                .map(|s| s.name.clone())
                .collect();
            for state in &board.states {
                if state.terminal || reach.reaches_one_of(&state.name, &goals) {
                    continue;
                }
                out.push(finding(
                    self,
                    state.path.clone(),
                    state_subject(board, &state.name),
                    format!(
                        "state '{}' on board '{}' cannot reach a terminal",
                        state.name, board.entity
                    ),
                ));
            }
        }
    }
}

/// An unguarded cycle that can avoid every terminal. Fires only when a
/// guarantee is present. A self-loop stays `fsm/unbounded-self-loop`.
#[derive(Debug)]
pub struct UnboundedCycle;
impl Rule for UnboundedCycle {
    fn id(&self) -> &'static str {
        "fsm/unbounded-cycle"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for board in &input.boards {
            if board.guarantee.is_empty() {
                continue;
            }
            let reach = Reachability::new(&board.state_names(), board.initial(), &board.edges());
            let goals: BTreeSet<String> = board
                .states
                .iter()
                .filter(|s| s.terminal)
                .map(|s| s.name.clone())
                .collect();
            for state in &board.states {
                // A side trip such as `hold` / `release` is a cycle, and it
                // is legal when the job can still reach a terminal. The
                // finding is the cycle that has no such path.
                if state.terminal
                    || !on_unguarded_cycle(board, &state.name)
                    || reach.reaches_one_of(&state.name, &goals)
                {
                    continue;
                }
                out.push(finding(
                    self,
                    state.path.clone(),
                    state_subject(board, &state.name),
                    format!(
                        "state '{}' on board '{}' sits on an unguarded cycle that can avoid every terminal",
                        state.name, board.entity
                    ),
                ));
            }
        }
    }
}

/// `fail` on an infer edge. With a guarantee, the failure state is the
/// next state on the spine, or the edge is an `aside` escape.
#[derive(Debug)]
pub struct InferFail;
impl Rule for InferFail {
    fn id(&self) -> &'static str {
        "fsm/infer-fail"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for board in &input.boards {
            let names = board.state_names();
            for t in &board.transitions {
                let has_infer = t.actions.iter().any(|action| {
                    action.get("action_type").and_then(|v| v.as_str()) == Some("INFER")
                });
                let fail = t.fail_state.as_deref().filter(|name| !name.is_empty());
                let Some(fail) = fail else {
                    if has_infer {
                        out.push(finding(
                            self,
                            transition_path(board, t),
                            transition_subject(board, t),
                            format!(
                                "transition '{}' on '{}' calls a model and names no fail state",
                                t.event, board.entity
                            ),
                        ));
                    }
                    continue;
                };
                if !names.iter().any(|name| name == fail) {
                    out.push(finding(
                        self,
                        transition_path(board, t),
                        transition_subject(board, t),
                        format!("`{fail}` is not one of the workflow's states"),
                    ));
                    continue;
                }
                if board.guarantee.is_empty() || t.aside {
                    continue;
                }
                let Some(from_i) = spine_at(&board.guarantee, &t.from) else {
                    continue;
                };
                let next = from_i
                    .checked_add(1)
                    .and_then(|index| board.guarantee.get(index))
                    .map(String::as_str);
                if next == Some(fail) {
                    continue;
                }
                out.push(finding(
                    self,
                    transition_path(board, t),
                    transition_subject(board, t),
                    format!(
                        "fail state `{fail}` on '{}' is not the next guarantee state and the edge is not aside",
                        t.event
                    ),
                ));
            }
        }
    }
}

/// The position of state `name` in the guarantee spine, or `None` when the
/// spine does not list it.
fn spine_at(guarantee: &[String], name: &str) -> Option<usize> {
    guarantee.iter().position(|s| s == name)
}

/// Whether `t` advances exactly one step along the board's guarantee
/// spine (both ends on the spine, `to` directly after `from`).
fn is_spine_step(board: &Board, t: &Transition) -> bool {
    match (
        spine_at(&board.guarantee, &t.from),
        spine_at(&board.guarantee, &t.to),
    ) {
        (Some(from_i), Some(to_i)) => to_i == from_i.saturating_add(1),
        _ => false,
    }
}

/// The next spine state, when every row of `event` skips toward that
/// same state.
fn uniform_next<'a>(board: &'a Board, event: &str) -> Option<&'a str> {
    let mut rows = board.transitions.iter().filter(|t| t.event == event);
    let first = rows.next()?;
    let from_i = spine_at(&board.guarantee, &first.from)?;
    let next = board.guarantee.get(from_i.saturating_add(1))?;
    let same = rows.all(|t| {
        t.to == first.to
            && spine_at(&board.guarantee, &t.from)
                .and_then(|i| board.guarantee.get(i.saturating_add(1)))
                .is_some_and(|step| step == next)
    });
    same.then_some(next.as_str())
}

/// `snake_case` of a `PascalCase` state name (`InProgress` becomes
/// `in_progress`), for generated event names. Only ASCII capitals start a
/// new word.
fn snake(name: &str) -> String {
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        if c.is_ascii_uppercase() && i > 0 {
            out.push('_');
        }
        for lower in c.to_lowercase() {
            out.push(lower);
        }
    }
    out
}

/// An unused event name for a suggested transition filling the guarantee
/// gap `from` → `to`: `step_<from>_<to>`, or the first free
/// `step_<from>_<to>_<n>` counting up from `n = 2`. The board has finitely
/// many transitions, so a free name is always found.
fn gap_event(board: &Board, from: &str, to: &str) -> String {
    let base = format!("step_{}_{}", snake(from), snake(to));
    if !board.transitions.iter().any(|t| t.event == base) {
        return base;
    }
    let mut n: usize = 2;
    loop {
        let name = format!("{base}_{n}");
        if !board.transitions.iter().any(|t| t.event == name) {
            return name;
        }
        n += 1;
    }
}

/// An atom that changes on every retry cannot be a key. `job`, `event`,
/// and `client_key` are the stable words. A field is stable unless its
/// type is `date` or `datetime`. `timestamp` and `event_timestamp` are
/// never stable, so they do not compile into a key.
#[must_use]
pub fn idempotency_forms_key(parts: &[String], field_types: &[(&str, &str)]) -> bool {
    !parts.is_empty() && parts.iter().all(|part| !atom_unstable(part, field_types))
}

/// Whether idempotency atom `part` changes from one retry to the next:
/// `timestamp` and `event_timestamp` always do, a field typed `date` or
/// `datetime` in `field_types` does, and `job`, `event`, `client_key` and
/// any other field never do.
fn atom_unstable(part: &str, field_types: &[(&str, &str)]) -> bool {
    if matches!(part, "job" | "event" | "client_key") {
        return false;
    }
    if matches!(part, "timestamp" | "event_timestamp") {
        return true;
    }
    field_types
        .iter()
        .any(|(name, ty)| *name == part && matches!(*ty, "date" | "datetime"))
}

/// A date, a datetime, or a timestamp on an idempotency clause.
#[derive(Debug)]
pub struct IdempotencyUnstable;
impl Rule for IdempotencyUnstable {
    fn id(&self) -> &'static str {
        "fsm/idempotency-unstable"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for board in &input.boards {
            let fields: Vec<(&str, &str)> = input
                .entities
                .iter()
                .find(|e| e.name == board.entity)
                .map(|e| {
                    e.fields
                        .iter()
                        .map(|f| (f.key.as_str(), f.field_type.as_str()))
                        .collect()
                })
                .unwrap_or_default();
            if !board.idempotency.is_empty() && !idempotency_forms_key(&board.idempotency, &fields)
            {
                out.push(unstable(self, board, None, &board.idempotency, &fields));
            }
            for t in &board.transitions {
                if t.idempotency.is_empty() || idempotency_forms_key(&t.idempotency, &fields) {
                    continue;
                }
                out.push(unstable(self, board, Some(t), &t.idempotency, &fields));
            }
        }
    }
}

/// The `fsm/idempotency-unstable` finding for one clause: the board's
/// workflow-level clause when `transition` is `None`, otherwise that
/// transition's. Its suggestion rewrites the clause keeping only the stable
/// atoms.
fn unstable(
    rule: &IdempotencyUnstable,
    board: &Board,
    transition: Option<&Transition>,
    parts: &[String],
    fields: &[(&str, &str)],
) -> Finding {
    let (path, subject) = match transition {
        Some(t) => (transition_path(board, t), transition_subject(board, t)),
        None => (
            format!("{}/idempotency", board.path()),
            Some(Subject::new("board", board.entity.clone())),
        ),
    };
    let kept: Vec<String> = parts
        .iter()
        .filter(|part| !atom_unstable(part, fields))
        .cloned()
        .collect();
    let mut found = finding(
        rule,
        path,
        subject,
        format!(
            "idempotency on '{}' uses an atom that changes on every retry",
            board.entity
        ),
    );
    found.suggestion = Some(Suggestion::set_idempotency(
        &board.entity,
        transition.map(|t| t.event.as_str()),
        &kept,
    ));
    found
}

/// A workflow that names no retry key. The suggestion writes
/// `job, event, client_key`. A clause the author already wrote, including
/// a shorter atom list, is an override and stays. Without a clause the
/// engine dedupes only a firing that carries a client key; a keyless firing
/// appends every time.
#[derive(Debug)]
pub struct IdempotencyOmitted;
impl Rule for IdempotencyOmitted {
    fn id(&self) -> &'static str {
        "fsm/idempotency-omitted"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for board in &input.boards {
            if !board.idempotency.is_empty() {
                continue;
            }
            let mut found = finding(
                self,
                format!("{}/idempotency", board.path()),
                Some(Subject::new("board", board.entity.clone())),
                format!("workflow '{}' names no retry key", board.entity),
            );
            found.suggestion = Some(Suggestion::suggest_retry_key(&board.entity));
            out.push(found);
        }
    }
}

/// A workflow that says `enforce actors` but names no `by` role on any
/// transition. Nothing is restricted, which is rarely what the author meant.
#[derive(Debug)]
pub struct EnforceActorsEmpty;
impl Rule for EnforceActorsEmpty {
    fn id(&self) -> &'static str {
        "fsm/enforce-actors-empty"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for board in &input.boards {
            if !board.enforce_actors || board.transitions.iter().any(|t| !t.actors.is_empty()) {
                continue;
            }
            out.push(finding(
                self,
                format!("{}/enforce_actors", board.path()),
                Some(Subject::new("board", board.entity.clone())),
                format!(
                    "workflow '{}' enforces actors but no transition names `by`, so nothing is restricted",
                    board.entity
                ),
            ));
        }
    }
}

/// Whether `state` lies on a cycle made only of unguarded, non-self-loop
/// transitions: a loop a job could be driven around with nothing to stop
/// it. Depth-first from `state`'s unguarded successors back to `state`.
fn on_unguarded_cycle(board: &Board, state: &str) -> bool {
    let mut stack: Vec<String> = board
        .transitions
        .iter()
        .filter(|t| t.from == state && t.to != t.from && t.guard.is_none())
        .map(|t| t.to.clone())
        .collect();
    let mut seen = BTreeSet::new();
    while let Some(cur) = stack.pop() {
        if cur == state {
            return true;
        }
        if !seen.insert(cur.clone()) {
            continue;
        }
        for t in &board.transitions {
            if t.from == cur && t.guard.is_none() && t.to != t.from {
                stack.push(t.to.clone());
            }
        }
    }
    false
}

/// More than [`MAX_STATES`] states.
#[derive(Debug)]
pub struct TooManyStates;
impl Rule for TooManyStates {
    fn id(&self) -> &'static str {
        "fsm/too-many-states"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for board in &input.boards {
            if board.states.len() > MAX_STATES {
                out.push(finding(
                    self,
                    format!("{}/states", board.path()),
                    Some(Subject::new("board", board.entity.clone())),
                    format!(
                        "board '{}' declares {} states; the limit is {MAX_STATES}",
                        board.entity,
                        board.states.len()
                    ),
                ));
            }
        }
    }
}

/// An `sla` block the engine could not run.
#[derive(Debug)]
pub struct SlaMalformed;
impl Rule for SlaMalformed {
    fn id(&self) -> &'static str {
        "fsm/sla-malformed"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for board in &input.boards {
            for state in &board.states {
                let Some(sla) = &state.sla else { continue };
                let path = format!("{}/sla", state.path);
                let detail = if state.terminal {
                    Some("sla is not allowed on a terminal state".to_owned())
                } else if sla
                    .get("threshold_secs")
                    .and_then(Value::as_u64)
                    .is_none_or(|n| n == 0)
                {
                    Some("sla.threshold_secs must be > 0".to_owned())
                } else {
                    sla.get("actions")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(|a| a.get("action_type").and_then(Value::as_str))
                        .find(|t| !SLA_ALLOWED_ACTION_TYPES.contains(t))
                        .map(|t| format!("sla action_type '{t}' cannot be enqueued"))
                };
                if let Some(detail) = detail {
                    out.push(finding(
                        self,
                        path,
                        state_subject(board, &state.name),
                        format!("state '{}': {detail}", state.name),
                    ));
                }
            }
        }
    }
}

/// No display labels on a board whose entity is not a job.
#[derive(Debug)]
pub struct MissingUiAliases;
impl Rule for MissingUiAliases {
    fn id(&self) -> &'static str {
        "fsm/missing-ui-aliases"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for board in &input.boards {
            let has = board
                .ui_aliases
                .as_ref()
                .is_some_and(|(s, p)| !s.is_empty() && !p.is_empty());
            if !has && !board.entity.eq_ignore_ascii_case("job") {
                out.push(finding(
                    self,
                    format!("{}/ui_aliases", board.path()),
                    Some(Subject::new("board", board.entity.clone())),
                    format!("board '{}' has no display labels", board.entity),
                ));
            }
        }
    }
}

/// An event that is not `snake_case`.
#[derive(Debug)]
pub struct EventNotVerb;
impl Rule for EventNotVerb {
    fn id(&self) -> &'static str {
        "fsm/event-not-verb"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for board in &input.boards {
            for t in &board.transitions {
                if !is_snake_case(&t.event) {
                    out.push(finding(
                        self,
                        format!("{}/event", transition_path(board, t)),
                        transition_subject(board, t),
                        format!("event '{}' is not snake_case", t.event),
                    ));
                }
            }
        }
    }
}

/// A schema keyed in another dialect than the engine's.
#[derive(Debug)]
pub struct DialectMismatch;
impl Rule for DialectMismatch {
    fn id(&self) -> &'static str {
        "fsm/dialect-mismatch"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for note in &input.dialect {
            out.push(finding(self, note.path.clone(), None, note.note.clone()));
        }
    }
}
