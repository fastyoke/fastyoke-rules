// SPDX-FileCopyrightText: 2026 FastYoke, Inc.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! `script/*` and `style/*` — component scripts: the grant kind a script may carry, the shared `use` namespace, the
//! sidecar a component must bring, and the projection that could have
//! been a view.

use super::{finding, Rule};
use crate::input::{RuleInput, Script};
use crate::report::{Finding, Subject};

/// Words a React component that holds state or effects would use; a
/// component without them and without a grant is a projection a `view`
/// can express. A substring heuristic over the source, documented as such.
const STATEFUL_HOOKS: &[&str] = &["useState", "useEffect", "useRef", "useReducer"];

/// The finding subject for `script`, by name.
fn subject(script: &Script) -> Subject {
    Subject::new("script", script.name.clone())
}

/// The JSON pointer of `script` in the document.
fn path(script: &Script) -> String {
    format!("/scripts/{}", script.index)
}

/// A component with a `using db` grant, or any other kind with `using sdk`.
#[derive(Debug)]
pub struct GrantKind;
impl Rule for GrantKind {
    fn id(&self) -> &'static str {
        "script/grant-kind"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for script in &input.scripts {
            let sdk = script.grants.iter().any(|g| g.starts_with("sdk:"));
            let db = script.grants.iter().any(|g| !g.starts_with("sdk:"));
            let wrong = if script.is_component { db } else { sdk };
            if wrong {
                out.push(finding(
                    self,
                    path(script),
                    Some(subject(script)),
                    if script.is_component {
                        format!("component '{}' carries a `using db` grant; a component's grant is `using sdk …`", script.name)
                    } else {
                        format!("{} '{}' carries a `using sdk` grant; only a component takes one", script.kind, script.name)
                    },
                ));
            }
        }
    }
}

/// A component with the same name as a view: `use` resolves one namespace.
#[derive(Debug)]
pub struct DuplicateName;
impl Rule for DuplicateName {
    fn id(&self) -> &'static str {
        "script/duplicate-name"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for script in input.scripts.iter().filter(|s| s.is_component) {
            if input.views.iter().any(|v| v.name == script.name) {
                out.push(finding(
                    self,
                    path(script),
                    Some(subject(script)),
                    format!(
                        "component '{}' shares its name with a view; `use` cannot tell them apart",
                        script.name
                    ),
                ));
            }
        }
    }
}

/// A component whose source is not carried: the server builds from `source`,
/// so a document that names a sidecar without inlining it cannot install.
#[derive(Debug)]
pub struct MissingSidecar;
impl Rule for MissingSidecar {
    fn id(&self) -> &'static str {
        "script/missing-sidecar"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for script in input.scripts.iter().filter(|s| s.is_component) {
            if script.source.as_deref().is_none_or(|s| s.trim().is_empty()) {
                out.push(finding(
                    self,
                    path(script),
                    Some(subject(script)),
                    format!(
                        "component '{}' names {} but carries no source; inline the sidecar before install",
                        script.name,
                        script.path.as_deref().map_or_else(|| "no sidecar".to_owned(), |p| format!("`{p}`"))
                    ),
                ));
            }
        }
    }
}

/// A component with no grant and no state hooks: a projection of its
/// props, which a `view` expresses without code.
#[derive(Debug)]
pub struct PreferView;
impl Rule for PreferView {
    fn id(&self) -> &'static str {
        "style/prefer-view"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for script in input
            .scripts
            .iter()
            .filter(|s| s.is_component && s.grants.is_empty())
        {
            let Some(source) = &script.source else {
                continue;
            };
            if !STATEFUL_HOOKS.iter().any(|h| source.contains(h)) {
                out.push(finding(
                    self,
                    path(script),
                    Some(subject(script)),
                    format!(
                        "component '{}' has no grant and no state; a `view` over the same props renders it without code",
                        script.name
                    ),
                ));
            }
        }
    }
}

/// A `json` prop: nothing checks what a `use` passes.
#[derive(Debug)]
pub struct UntypedProp;
impl Rule for UntypedProp {
    fn id(&self) -> &'static str {
        "style/untyped-prop"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for script in input.scripts.iter().filter(|s| s.is_component) {
            for (name, prop_type) in &script.props {
                if prop_type == "json" {
                    out.push(finding(
                        self,
                        format!("{}/props/{name}", path(script)),
                        Some(subject(script)),
                        format!("prop '{name}' of component '{}' is `json`; a typed prop lets the inspector and the mount check it", script.name),
                    ));
                }
            }
        }
    }
}
