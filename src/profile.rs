// SPDX-FileCopyrightText: 2026 FastYoke, Inc.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Profiles: a [`Profile`] names the context a document is linted in,
//! selects the rules that apply there and may lower (never raise) a
//! severity.
//!
//! `tenant`, `internal` and `reconstructed` cover the ways a document
//! reaches the server; `legacy-asset` and `draft` cover shipped listings
//! and documents mid-edit; `cli` and `schema` narrow to the families their
//! input carries. `clinical` selects the personal-data bundle and nothing
//! else.

use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::catalog::RuleMeta;
use crate::input::RuleInput;
use crate::report::Severity;

/// A named selection of rules with severity overrides.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Profile {
    /// Every rule at its default severity: the materializer's tenant
    /// install, `POST`/`PUT /tenant-yokes`, `/yoke-draft`, MCP `yoke.lint`.
    Tenant,
    /// Every rule but `meta/engine-in-tenant-mode`: the code emitter and
    /// the super-admin export.
    Internal,
    /// A document reconstructed from an installed app: a legacy `Cancelled`
    /// state and the reconstruction's own placeholders are tolerated.
    Reconstructed,
    /// A shipped const listing: the dialect and placement rules the
    /// hand-authored assets predate are warnings; seed warnings are info;
    /// `meta/engine-in-tenant-mode` is not selected, since a shipped
    /// listing installs through its installer, never the tenant path.
    LegacyAsset,
    /// A source on the command line or in an editor: pages and seed are
    /// linted when present.
    Cli,
    /// The Studio while editing: every error is a warning except the three
    /// the canvas cannot render past.
    Draft,
    /// One FSM schema: the `fsm/*` family only.
    Schema,
    /// Personal data, its mask, inference over it, and the human fail state.
    /// Other rules stay off. This is not a new vocabulary.
    Clinical,
}

impl Profile {
    /// Every profile, for docs and tests.
    pub const ALL: &'static [Profile] = &[
        Profile::Tenant,
        Profile::Internal,
        Profile::Reconstructed,
        Profile::LegacyAsset,
        Profile::Cli,
        Profile::Draft,
        Profile::Schema,
        Profile::Clinical,
    ];

    /// The kebab-case name on the wire.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Profile::Tenant => "tenant",
            Profile::Internal => "internal",
            Profile::Reconstructed => "reconstructed",
            Profile::LegacyAsset => "legacy-asset",
            Profile::Cli => "cli",
            Profile::Draft => "draft",
            Profile::Schema => "schema",
            Profile::Clinical => "clinical",
        }
    }

    /// Whether the profile runs `rule` over `input`.
    #[must_use]
    pub fn selects(self, rule: &RuleMeta, input: &RuleInput) -> bool {
        if rule.id == "entity/pii-unmasked" {
            return self == Profile::Clinical;
        }
        match self {
            Profile::Tenant | Profile::Reconstructed | Profile::Draft => true,
            Profile::Internal | Profile::LegacyAsset => rule.id != "meta/engine-in-tenant-mode",
            Profile::Cli => match rule.family {
                "page" => !input.pages.is_empty(),
                "seed" => input.seed.is_some(),
                _ => true,
            },
            Profile::Schema => rule.family == "fsm",
            Profile::Clinical => matches!(
                rule.id,
                "entity/pii-unmarked" | "effect/infer-over-pii" | "fsm/infer-fail"
            ),
        }
    }

    /// The severity the profile assigns to a finding of `rule`, given the
    /// rule's default: only ever lower.
    #[must_use]
    pub fn severity(self, rule: &str, family: &str, default: Severity) -> Severity {
        let lowered = match self {
            Profile::Tenant
            | Profile::Internal
            | Profile::Cli
            | Profile::Schema
            | Profile::Clinical => None,
            Profile::Reconstructed => match rule {
                "fsm/cancelled-state" => Some(Severity::Warning),
                "fsm/missing-ui-aliases" | "page/title-block-in-layout" => Some(Severity::Info),
                _ => None,
            },
            Profile::LegacyAsset => match rule {
                "fsm/dialect-mismatch"
                | "page/block-placement"
                | "page/unknown-block-type"
                | "script/missing-sidecar" => Some(Severity::Warning),
                _ if family == "seed" && default == Severity::Warning => Some(Severity::Info),
                _ => None,
            },
            Profile::Draft => match rule {
                "fsm/unknown-state" | "fsm/initial-state-count" | "page/custom-page-extension" => {
                    None
                }
                _ if default == Severity::Error => Some(Severity::Warning),
                _ => None,
            },
        };
        match lowered {
            Some(s) if s < default => s,
            _ => default,
        }
    }
}

/// An unknown profile name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownProfile(pub String);

impl std::fmt::Display for UnknownProfile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "unknown profile {:?}", self.0)
    }
}

impl FromStr for Profile {
    type Err = UnknownProfile;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Profile::ALL
            .iter()
            .copied()
            .find(|p| p.as_str() == s || p.as_str().replace('-', "_") == s)
            .ok_or_else(|| UnknownProfile(s.to_owned()))
    }
}
