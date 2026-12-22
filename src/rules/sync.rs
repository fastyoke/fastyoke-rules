// SPDX-FileCopyrightText: 2026 FastYoke, Inc.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! `sync/*` — where a device may keep a copy of an entity's records.
//!
//! An entity can declare a `place`: `replicated` (a read-only copy on the
//! device) or `edge` (the device writes locally and syncs back), with a
//! `conflict` policy saying how a sync resolves a disagreement with the
//! cloud row. These rules check that the policy fits the place.

use super::{finding, Rule};
use crate::input::RuleInput;
use crate::report::{Finding, Subject};

/// Whether `conflict` is one of the three policies the sync handler
/// knows: `lww` (last write wins), `fsm` (replay the workflow) or `reject`.
fn edge_policy(conflict: &str) -> bool {
    matches!(conflict, "lww" | "fsm" | "reject")
}

/// `place replicated` is a read-only copy. The cloud row wins, so the
/// only conflict the device can name is `lww`.
#[derive(Debug)]
pub struct ReplicatedConflict;
impl Rule for ReplicatedConflict {
    fn id(&self) -> &'static str {
        "sync/replicated-conflict"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for entity in &input.entities {
            if entity.place.as_deref() != Some("replicated") {
                continue;
            }
            if entity.conflict.as_deref() == Some("lww") {
                continue;
            }
            out.push(finding(
                self,
                format!("/entities/{}", entity.index),
                Some(Subject::new("entity", entity.name.clone())),
                format!("'{}' is replicated and must use conflict lww", entity.name),
            ));
        }
    }
}

/// `place edge` writes on the device. The handler knows three policies.
#[derive(Debug)]
pub struct EdgeConflict;
impl Rule for EdgeConflict {
    fn id(&self) -> &'static str {
        "sync/edge-conflict"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for entity in &input.entities {
            if entity.place.as_deref() != Some("edge") {
                continue;
            }
            let conflict = entity.conflict.as_deref().unwrap_or("");
            if edge_policy(conflict) {
                continue;
            }
            out.push(finding(
                self,
                format!("/entities/{}", entity.index),
                Some(Subject::new("entity", entity.name.clone())),
                format!(
                    "'{}' is an edge copy and must use conflict lww, fsm, or reject",
                    entity.name
                ),
            ));
        }
    }
}

/// `conflict fsm` replays the workflow. An entity with no workflow has
/// nothing to fold.
#[derive(Debug)]
pub struct FsmNeedsWorkflow;
impl Rule for FsmNeedsWorkflow {
    fn id(&self) -> &'static str {
        "sync/fsm-needs-workflow"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for entity in &input.entities {
            if entity.conflict.as_deref() != Some("fsm") {
                continue;
            }
            let has_workflow = input.boards.iter().any(|board| board.entity == entity.name);
            if has_workflow {
                continue;
            }
            out.push(finding(
                self,
                format!("/entities/{}", entity.index),
                Some(Subject::new("entity", entity.name.clone())),
                format!("'{}' uses conflict fsm and has no workflow", entity.name),
            ));
        }
    }
}
