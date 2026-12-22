// SPDX-FileCopyrightText: 2026 FastYoke, Inc.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! The one report shape: [`Finding`] inside [`Report`],
//! JSON-serializable and ordered deterministically by `(rule, path)`. This
//! is the wire contract for `fy app lint --json`, MCP `yoke.lint`, the
//! Studio's Problems panel, the LLM repair loop and CI.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// How a finding bears on the document: `error` blocks, `warning`
/// surfaces, `info` advises. Ordered so a profile can only lower one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    /// Advice.
    Info,
    /// Surfaced, never blocking.
    Warning,
    /// Blocks where the consumer gates.
    Error,
}

impl Severity {
    /// The lowercase name on the wire.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Severity::Info => "info",
            Severity::Warning => "warning",
            Severity::Error => "error",
        }
    }
}

/// What a finding is about, so a surface can select it: a board (`Lead`),
/// a state (`Lead:Qualified`), a transition (`Lead:qualify`), a page slug,
/// a block id, an entity, a field (`Lead.email`), a query, a script, a
/// seed row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Subject {
    /// `board`, `state`, `transition`, `page`, `block`, `entity`, `field`,
    /// `query`, `script`, `seed`, `nav`, `app`.
    pub kind: String,
    /// The subject's id in the vocabulary above.
    pub id: String,
}

impl Subject {
    /// Build a subject.
    #[must_use]
    pub fn new(kind: &str, id: impl Into<String>) -> Self {
        Self {
            kind: kind.to_owned(),
            id: id.into(),
        }
    }
}

/// A source span, in UTF-8 byte offsets, when the input came from a
/// source (the language's `from_ast`); absent for a document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span {
    /// Byte offset of the first byte.
    pub start: usize,
    /// Byte offset one past the last byte.
    pub end: usize,
}

/// A repair an agent can apply without choosing. `ops` are edit
/// operations in the language's `EditOp` JSON (`{"op":"add_state",…}`).
/// The ruleset does not apply them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Suggestion {
    /// Why this repair is the one the finding allows.
    pub because: String,
    /// One or more edit operations. Empty is not a suggestion; leave
    /// [`Finding::suggestion`] unset instead.
    pub ops: Vec<Value>,
}

impl Suggestion {
    /// Declare `name` on `board`. The caller has decided the name is a
    /// state the grammar can add.
    #[must_use]
    pub fn declare_state(board: &str, name: &str) -> Self {
        Self {
            because: format!("declare `{name}` on `{board}`; a transition already names it"),
            ops: vec![serde_json::json!({
                "op": "add_state",
                "board": board,
                "name": name,
            })],
        }
    }

    /// Insert the transition `event: from -> to`.
    #[must_use]
    pub fn insert_transition(board: &str, event: &str, from: &str, to: &str) -> Self {
        Self {
            because: format!("insert `{event}` so `{from}` reaches `{to}` on `{board}`"),
            ops: vec![serde_json::json!({
                "op": "add_transition",
                "board": board,
                "event": event,
                "from": [from],
                "to": to,
            })],
        }
    }

    /// Retarget `event` at `to`.
    #[must_use]
    pub fn retarget(board: &str, event: &str, to: &str, because: impl Into<String>) -> Self {
        Self {
            because: because.into(),
            ops: vec![serde_json::json!({
                "op": "repoint_transition",
                "board": board,
                "event": event,
                "to": to,
            })],
        }
    }

    /// Mark `event` aside.
    #[must_use]
    pub fn mark_aside(board: &str, event: &str) -> Self {
        Self {
            because: format!(
                "mark `{event}` aside on `{board}`; it is not a step of the guarantee"
            ),
            ops: vec![serde_json::json!({
                "op": "toggle_aside",
                "board": board,
                "event": event,
                "aside": true,
            })],
        }
    }

    /// Suggest `job, event, client_key` on a workflow that names no key.
    #[must_use]
    pub fn suggest_retry_key(board: &str) -> Self {
        Self {
            because: format!("name the retry key on `{board}` as job, event, client_key"),
            ops: vec![serde_json::json!({
                "op": "set_idempotency",
                "board": board,
                "parts": ["job", "event", "client_key"],
            })],
        }
    }

    /// Set or clear an idempotency clause. Empty `parts` removes it.
    #[must_use]
    pub fn set_idempotency(board: &str, event: Option<&str>, parts: &[String]) -> Self {
        let mut op = serde_json::json!({
            "op": "set_idempotency",
            "board": board,
            "parts": parts,
        });
        if let (Some(event), Some(map)) = (event, op.as_object_mut()) {
            map.insert("event".to_owned(), serde_json::json!(event));
        }
        Self {
            because: format!(
                "drop the unstable atom on `{board}`; a date or a timestamp changes on every retry"
            ),
            ops: vec![op],
        }
    }

    /// Remove `name` from `board`. The caller has decided nothing
    /// references it and it is not the initial state.
    #[must_use]
    pub fn drop_state(board: &str, name: &str) -> Self {
        Self {
            because: format!(
                "drop `{name}` from `{board}`; nothing names it and it is not the initial state"
            ),
            ops: vec![serde_json::json!({
                "op": "delete_state",
                "board": board,
                "name": name,
            })],
        }
    }
}

/// Whether `name` can be added as a state without immediately breaking
/// another rule: `PascalCase`, and not the reserved `Cancelled` state.
#[must_use]
pub fn declarable_state_name(name: &str) -> bool {
    if name == "Cancelled" {
        return false;
    }
    let mut chars = name.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_uppercase())
        && chars.all(|c| c.is_ascii_alphanumeric())
}

/// One finding of one rule.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Finding {
    /// The rule id, `family/name`.
    pub rule: String,
    /// The severity after the profile's overrides.
    pub severity: Severity,
    /// A JSON pointer into the linted input: `/boards/0/transitions/2/to`
    /// in a compiled document, `/transitions/2/to` in a bare FSM schema. A
    /// finding about a missing key points where that key would go.
    pub path: String,
    /// What the finding is about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<Subject>,
    /// The message.
    pub message: String,
    /// How to fix it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
    /// Where it sits in the source, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub span: Option<Span>,
    /// A mechanical repair, when one exists. Absent when applying an edit
    /// would choose a meaning the finding does not decide.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggestion: Option<Suggestion>,
}

/// The findings of one run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Report {
    /// [`crate::catalog::RULESET_VERSION`] at the time of the run.
    pub ruleset_version: String,
    /// The profile the run used.
    pub profile: String,
    /// Findings ordered by `(rule, path)`.
    pub findings: Vec<Finding>,
}

impl Report {
    /// Order the findings by `(rule, path, message)` and drop duplicates:
    /// the order every consumer sees, whichever rule added a finding last.
    pub fn normalize(&mut self) {
        self.findings
            .sort_by(|a, b| (&a.rule, &a.path, &a.message).cmp(&(&b.rule, &b.path, &b.message)));
        self.findings
            .dedup_by(|a, b| a.rule == b.rule && a.path == b.path && a.message == b.message);
    }

    /// The findings of severity `error`.
    pub fn errors(&self) -> impl Iterator<Item = &Finding> {
        self.findings
            .iter()
            .filter(|f| f.severity == Severity::Error)
    }

    /// Whether any finding is an error.
    #[must_use]
    pub fn has_errors(&self) -> bool {
        self.errors().next().is_some()
    }

    /// The first error's message, for clients that read only a string.
    #[must_use]
    pub fn message(&self) -> Option<String> {
        self.errors()
            .next()
            .map(|f| format!("{}: {}", f.rule, f.message))
    }
}
