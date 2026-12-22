// SPDX-FileCopyrightText: 2026 FastYoke, Inc.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! `view/*` — declared views and their mounts.
//!
//! The language's binder reports name, arity, type and scope errors with
//! source spans when it compiles a source. This crate re-reports the ones
//! it can check from a compiled document (a document stored on the server
//! has no source) and owns the structural checks.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use super::{finding, Rule};
use crate::input::{Block, RuleInput, View};
use crate::report::{Finding, Subject};

/// The finding subject for `view`, by name. Returns an `Option` because
/// the finding constructor takes one.
#[allow(clippy::unnecessary_wraps)]
fn view_subject(view: &View) -> Option<Subject> {
    Some(Subject::new("view", view.name.clone()))
}

/// The finding subject for `block`, by compiled id; empty when the block
/// carries none.
#[allow(clippy::unnecessary_wraps)]
fn block_subject(block: &Block) -> Option<Subject> {
    Some(Subject::new("block", block.id.clone().unwrap_or_default()))
}

/// Every `{"type": "view"}` mount of the document, with the view it names
/// and its `args` keys.
fn mounts(input: &RuleInput) -> Vec<(&Block, Option<&str>, Vec<String>)> {
    let blocks = input
        .pages
        .iter()
        .flat_map(|p| p.blocks.iter())
        .chain(input.contributions.iter().flat_map(|c| c.blocks.iter()))
        .chain(input.views.iter().flat_map(|v| v.root.iter()));
    blocks
        .filter(|b| b.block_type == "view")
        .map(|b| {
            let config = b.config.as_object();
            let target = config.and_then(|c| c.get("view")).and_then(Value::as_str);
            let args: Vec<String> = config
                .and_then(|c| c.get("args"))
                .and_then(Value::as_object)
                .map(|a| a.keys().cloned().collect())
                .unwrap_or_default();
            (b, target, args)
        })
        .collect()
}

/// A `use` naming no declared view.
#[derive(Debug)]
pub struct UnknownView;
impl Rule for UnknownView {
    fn id(&self) -> &'static str {
        "view/unknown-view"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for (block, target, _) in mounts(input) {
            let known = target.is_some_and(|t| input.views.iter().any(|v| v.name == t));
            if !known {
                out.push(finding(
                    self,
                    block.path.clone(),
                    block_subject(block),
                    format!(
                        "the mount names no declared view ('{}')",
                        target.unwrap_or("")
                    ),
                ));
            }
        }
    }
}

/// A `use` whose arguments do not match the view's parameters.
#[derive(Debug)]
pub struct Arity;
impl Rule for Arity {
    fn id(&self) -> &'static str {
        "view/arity"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for (block, target, args) in mounts(input) {
            let Some(view) = target.and_then(|t| input.views.iter().find(|v| v.name == t)) else {
                continue;
            };
            let params: BTreeSet<&str> = view.params.iter().map(|(n, _, _)| n.as_str()).collect();
            let given: BTreeSet<&str> = args.iter().map(String::as_str).collect();
            if params != given {
                out.push(finding(
                    self,
                    block.path.clone(),
                    block_subject(block),
                    format!(
                        "'{}' takes ({}); the mount passes ({})",
                        view.name,
                        params.iter().copied().collect::<Vec<_>>().join(", "),
                        given.iter().copied().collect::<Vec<_>>().join(", ")
                    ),
                ));
            }
        }
    }
}

/// A view that mounts itself through any chain of `use`s.
#[derive(Debug)]
pub struct RecursiveUse;
impl Rule for RecursiveUse {
    fn id(&self) -> &'static str {
        "view/recursive-use"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        let graph: BTreeMap<&str, Vec<&str>> = input
            .views
            .iter()
            .map(|v| {
                let targets = v
                    .root
                    .iter()
                    .filter(|b| b.block_type == "view")
                    .filter_map(|b| b.config.get("view").and_then(Value::as_str))
                    .collect();
                (v.name.as_str(), targets)
            })
            .collect();
        for view in &input.views {
            let mut trail = vec![view.name.as_str()];
            if reaches(&graph, view.name.as_str(), &mut trail) {
                out.push(finding(
                    self,
                    view.path(),
                    view_subject(view),
                    format!(
                        "'{}' mounts itself through {}",
                        view.name,
                        trail.join(" → ")
                    ),
                ));
            }
        }
    }
}

/// Whether the last view on `trail` reaches `target` through the graph;
/// `trail` ends with the closing edge when it does.
fn reaches<'a>(
    graph: &BTreeMap<&'a str, Vec<&'a str>>,
    target: &str,
    trail: &mut Vec<&'a str>,
) -> bool {
    let Some(current) = trail.last().copied() else {
        return false;
    };
    for next in graph.get(current).into_iter().flatten() {
        if *next == target {
            trail.push(next);
            return true;
        }
        if trail.contains(next) {
            continue;
        }
        trail.push(next);
        if reaches(graph, target, trail) {
            return true;
        }
        trail.pop();
    }
    false
}

/// An `each` nested more than two deep: every level multiplies requests.
#[derive(Debug)]
pub struct EachDepth;
impl Rule for EachDepth {
    fn id(&self) -> &'static str {
        "view/each-depth"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        let scopes = input
            .pages
            .iter()
            .map(|p| &p.blocks)
            .chain(input.contributions.iter().map(|c| &c.blocks))
            .chain(input.views.iter().map(|v| &v.root));
        for blocks in scopes {
            let eaches: Vec<&Block> = blocks.iter().filter(|b| b.block_type == "each").collect();
            for block in &eaches {
                let depth = eaches
                    .iter()
                    .filter(|outer| {
                        outer.path != block.path
                            && block.path.starts_with(&format!("{}/", outer.path))
                    })
                    .count()
                    + 1;
                if depth > 2 {
                    out.push(finding(
                        self,
                        block.path.clone(),
                        block_subject(block),
                        format!("an `each` nested {depth} deep issues a request per row of every level above it"),
                    ));
                }
            }
        }
    }
}

/// A view parameter no element reads.
#[derive(Debug)]
pub struct UnusedParam;
impl Rule for UnusedParam {
    fn id(&self) -> &'static str {
        "view/unused-param"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for view in &input.views {
            let text = view
                .root
                .iter()
                .map(|b| serde_json::to_string(&b.config).unwrap_or_default())
                .collect::<Vec<_>>()
                .join("\n");
            for (name, _, _) in &view.params {
                let read = text.contains(&format!("\"{name}.\""))
                    || text.contains(&format!("\"var\":\"{name}."))
                    || text.contains(&format!("\"Param\":\"{name}\""))
                    || text.contains(&format!("\"Param\":\"{name}."));
                if !read {
                    out.push(finding(
                        self,
                        view.path(),
                        view_subject(view),
                        format!("parameter '{name}' of '{}' is never read", view.name),
                    ));
                }
            }
        }
    }
}

/// A view no page, contribution or view mounts.
#[derive(Debug)]
pub struct NeverUsed;
impl Rule for NeverUsed {
    fn id(&self) -> &'static str {
        "view/never-used"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        let mounted: BTreeSet<&str> = mounts(input)
            .into_iter()
            .filter_map(|(_, t, _)| t)
            .collect();
        for view in &input.views {
            if !mounted.contains(view.name.as_str()) {
                out.push(finding(
                    self,
                    view.path(),
                    view_subject(view),
                    format!("'{}' is declared but nothing mounts it", view.name),
                ));
            }
        }
    }
}
