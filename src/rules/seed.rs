// SPDX-FileCopyrightText: 2026 FastYoke, Inc.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! `seed/*` — the demo or starter data a document ships: whether every
//! workflow lane has a job, whether seeded references resolve, and whether
//! a seed borrows another listing's ids without declaring the dependency.

use std::collections::BTreeSet;

use serde_json::Value;

use super::{finding, Rule};
use crate::input::RuleInput;
use crate::report::{Finding, Subject};

/// A non-terminal state with no seeded job on its board.
#[derive(Debug)]
pub struct EmptyLane;
impl Rule for EmptyLane {
    fn id(&self) -> &'static str {
        "seed/empty-lane"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        let Some(seed) = &input.seed else { return };
        if seed.jobs.is_empty() {
            return;
        }
        for board in &input.boards {
            let seeded_for_board = seed.jobs.iter().any(|j| {
                j.get("schema_name").and_then(Value::as_str) == Some(board.entity.as_str())
            });
            if !seeded_for_board {
                continue;
            }
            for state in &board.states {
                if state.terminal {
                    continue;
                }
                let covered = seed.jobs.iter().any(|j| {
                    j.get("schema_name").and_then(Value::as_str) == Some(board.entity.as_str())
                        && j.get("current_state").and_then(Value::as_str)
                            == Some(state.name.as_str())
                });
                if !covered {
                    out.push(finding(
                        self,
                        state.path.clone(),
                        Some(Subject::new(
                            "state",
                            format!("{}:{}", board.entity, state.name),
                        )),
                        format!(
                            "no seeded job sits in '{}' on board '{}'",
                            state.name, board.entity
                        ),
                    ));
                }
            }
        }
    }
}

/// A seed reference to a record the seed does not declare.
#[derive(Debug)]
pub struct DanglingRef;
impl Rule for DanglingRef {
    fn id(&self) -> &'static str {
        "seed/dangling-ref"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        let Some(seed) = &input.seed else { return };
        let ids: BTreeSet<&str> = seed
            .rows
            .values()
            .flatten()
            .filter_map(|r| r.get("id").and_then(Value::as_str))
            .collect();
        for (i, job) in seed.jobs.iter().enumerate() {
            let context = job
                .get("context_record_id")
                .or_else(|| job.get("context"))
                .and_then(Value::as_str);
            let Some(context) = context else { continue };
            let target = context
                .strip_prefix("$ref:")
                .and_then(|r| r.split('#').nth(1))
                .unwrap_or(context);
            if !ids.contains(target) {
                out.push(finding(
                    self,
                    format!("/seed/jobs/{i}/context_record_id"),
                    Some(Subject::new(
                        "seed",
                        job.get("id").and_then(Value::as_str).unwrap_or_default(),
                    )),
                    format!("seed job references '{context}', which no seeded row declares"),
                ));
            }
        }
    }
}

/// A seed id carrying another listing's prefix without a dependency.
#[derive(Debug)]
pub struct ForeignPrefix;
impl Rule for ForeignPrefix {
    fn id(&self) -> &'static str {
        "seed/foreign-prefix"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        let Some(seed) = &input.seed else { return };
        if input.known_seed_prefixes.is_empty() {
            return;
        }
        let own = input.meta.as_ref().map_or("", |m| m.slug.as_str());
        for (i, job) in seed.jobs.iter().enumerate() {
            let Some(context) = job.get("context_record_id").and_then(Value::as_str) else {
                continue;
            };
            for known in &input.known_seed_prefixes {
                let foreign = known.listing != own
                    && !known.listing.ends_with(&format!(".{own}"))
                    && seed.depends_on.as_deref() != Some(known.listing.as_str());
                if foreign && !known.prefix.is_empty() && context.starts_with(&known.prefix) {
                    out.push(finding(
                        self,
                        format!("/seed/jobs/{i}/context_record_id"),
                        Some(Subject::new("seed", context)),
                        format!(
                            "'{context}' carries the seed prefix of '{}' with no declared dependency",
                            known.listing
                        ),
                    ));
                }
            }
        }
    }
}
