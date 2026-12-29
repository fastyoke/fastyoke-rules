// SPDX-FileCopyrightText: 2026 FastYoke, Inc.
// SPDX-License-Identifier: Apache-2.0

#![doc = include_str!("../README.md")]
//!
//! # Modules
//!
//! - [`input`]: the normalized [`RuleInput`] every rule reads, and the two
//!   builders, [`from_compiled`] and [`from_schema_json`].
//! - [`catalog`]: [`CATALOG`], one [`RuleMeta`] per rule.
//! - [`rules`]: the rule implementations, one module per family.
//! - [`profile`]: which rules a [`Profile`] selects and how it adjusts severity.
//! - [`report`]: [`Finding`], [`Severity`] and [`Report`].
//! - [`pages`], [`block_registry`], [`reach`]: shared analysis the page,
//!   query and workflow rules build on.
//!
//! [`lint`] runs every rule the profile selects, applies the profile's
//! severity overrides, sorts findings by `(rule, path)` and stamps
//! [`RULESET_VERSION`].

#![forbid(unsafe_code)]

pub mod block_registry;
pub mod catalog;
pub mod input;
pub mod pages;
pub mod profile;
pub mod reach;
pub mod report;
pub mod rules;

pub use catalog::{Home, RuleMeta, CATALOG, RULESET_VERSION};
pub use input::{from_compiled, from_schema_json, RuleInput};
pub use profile::Profile;
pub use report::{declarable_state_name, Finding, Report, Severity, Span, Subject, Suggestion};
pub use rules::fsm::idempotency_forms_key;

/// The `JSONLogic` operators a guard may use.
///
/// `fsm/malformed-guard` reports a guard using any operator outside this
/// list. It mirrors the operator list the FastYoke server's guard evaluator
/// accepts, and a server-side test keeps the two equal, so a guard this
/// crate passes is one the server can evaluate.
pub const KNOWN_JSONLOGIC_OPERATORS: &[&str] = &[
    "==",
    "!=",
    "===",
    "!==",
    "!",
    "!!",
    "<",
    "<=",
    ">",
    ">=",
    "+",
    "-",
    "*",
    "/",
    "%",
    "max",
    "min",
    "merge",
    "in",
    "cat",
    "substr",
    "log",
    "var",
    "missing",
    "missing_some",
    "if",
    "?:",
    "or",
    "and",
    "map",
    "filter",
    "reduce",
    "all",
    "some",
    "none",
];

/// The action types the engine knows: the ones the server's outbox
/// delivers, the ones it runs inline inside a transition, and the three the
/// Yoke language introduces.
///
/// An action whose `type` is not listed is reported as unknown. The list
/// mirrors the language crate's action table (`fastyoke_lang::tables`), and
/// a test in that crate keeps the two equal.
pub const KNOWN_ACTION_TYPES: &[&str] = &[
    "WEBHOOK",
    "UPDATE_ENTITY",
    "BATCH_SPAWN",
    "ALGORITHM_EXECUTE",
    "WASM_EXECUTE",
    "INVENTORY_RECEIPT",
    "DAL_EXEC",
    "ROLLUP_RECOMPUTE",
    "LEDGER_APPEND",
    "ATTACH_FORM_SUBMISSION",
    "PROMOTE_FORM_TO_ENTITY",
    "SPAWN_JOB_FROM_FORM",
    "GENERATE_PUBLIC_LINK",
    "ISSUE_COC",
    "SHIFT_TIME_GENERATE_WEEK",
    "SHIFT_TIME_PUBLISH_WEEK",
    "CRM_MERGE_RECORDS",
    "CRM_REASSIGN_LEAD",
    "CRM_SEND_EMAIL",
    "CRM_RUN_SEQUENCE_STEP",
    "CRM_STOP_ENROLLMENTS",
    "VC_RUN_CHECKS",
    "VC_REQUEST_RESOLVED",
    "VC_SEND_REQUEST",
    "VC_SEND_REMINDER",
    "VC_RUN_APPROVED",
    "VC_QUOTE",
    "VC_ADD_VENDORS",
    "VC_DELETE_FILES",
    "INFER",
];

/// Lint `input` under `profile` and return the normalized [`Report`].
///
/// Runs every rule in [`rules::all`] that `profile` selects (see
/// [`Profile::selects`]), then passes each finding's severity through
/// [`Profile::severity`]. The rule's own severity is the starting point, so a
/// rule that raised a finding above its catalogue default keeps that raise
/// unless the profile lowers it. The report is stamped with
/// [`RULESET_VERSION`] and the profile's name, and [`Report::normalize`]
/// sorts the findings so the output is deterministic. An empty input yields
/// a report with no findings.
#[must_use]
pub fn lint(input: &RuleInput, profile: Profile) -> Report {
    let mut findings = Vec::new();
    for rule in rules::all() {
        let meta = rule.meta();
        if !profile.selects(meta, input) {
            continue;
        }
        rule.check(input, &mut findings);
    }
    for f in &mut findings {
        // A rule may raise its own finding above the default (a self-loop
        // that carries actions); the profile lowers from there, never
        // from the catalogue's default.
        let family = catalog::lookup(&f.rule).map_or("", |m| m.family);
        f.severity = profile.severity(&f.rule, family, f.severity);
    }
    let mut report = Report {
        ruleset_version: RULESET_VERSION.to_owned(),
        profile: profile.as_str().to_owned(),
        findings,
    };
    report.normalize();
    report
}

/// Lint a compiled Yoke document (the JSON the language emits) under
/// `profile`.
///
/// Shorthand for [`lint`] over [`from_compiled`]`(doc)`. Missing sections
/// normalize to empty collections rather than failing, so a partial
/// document (or a value that is not a document at all) still produces a
/// report.
#[must_use]
pub fn lint_compiled(doc: &serde_json::Value, profile: Profile) -> Report {
    lint(&from_compiled(doc), profile)
}

#[cfg(test)]
mod tests;
