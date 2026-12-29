// SPDX-FileCopyrightText: 2026 FastYoke, Inc.
// SPDX-License-Identifier: Apache-2.0

//! The rules: each a unit struct implementing [`Rule`], naming its
//! catalogue id and checking a [`RuleInput`]. One submodule per family.
//! No rule allocates beyond its findings; the graph rules share
//! [`crate::reach::Reachability`]. [`all`] lists them for [`crate::lint`].

use crate::catalog::{lookup, RuleMeta};
use crate::input::RuleInput;
use crate::report::{Finding, Severity, Subject};

pub mod binding;
pub mod effect;
pub mod entity;
pub mod fsm;
pub mod meta;
pub mod page;
pub mod playbook;
pub mod query;
pub mod script;
pub mod seed;
pub mod sync;
pub mod view;

/// A rule of the catalogue.
pub trait Rule: Sync + Send {
    /// The catalogue id.
    fn id(&self) -> &'static str;

    /// Run over `input`, appending findings.
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>);

    /// The catalogue entry.
    fn meta(&self) -> &'static RuleMeta {
        lookup(self.id()).unwrap_or(&MISSING_META)
    }
}

/// The entry a rule falls back to when its id is not in the catalogue —
/// the catalogue test makes that impossible, and the fallback keeps the
/// crate panic-free.
static MISSING_META: RuleMeta = RuleMeta {
    id: "meta/unknown-rule",
    family: "meta",
    default_severity: Severity::Info,
    since: "1.0",
    doc_ref: "",
    summary: "a rule without a catalogue entry",
    fix: "add the entry",
    home: crate::catalog::Home::Crate,
};

/// A finding of `rule` at `path`, at the rule's default severity.
pub(crate) fn finding(
    rule: &dyn Rule,
    path: impl Into<String>,
    subject: Option<Subject>,
    message: impl Into<String>,
) -> Finding {
    let meta = rule.meta();
    Finding {
        rule: meta.id.to_owned(),
        severity: meta.default_severity,
        path: path.into(),
        subject,
        message: message.into(),
        fix: Some(meta.fix.to_owned()),
        span: None,
        suggestion: None,
    }
}

/// Every rule the crate implements, in catalogue order.
#[must_use]
pub fn all() -> &'static [&'static dyn Rule] {
    ALL
}

/// The registry behind [`all`]: one instance of every rule implemented in
/// this crate. A rule catalogued with [`crate::catalog::Home::Hub`] is
/// absent. Keep it in [`crate::CATALOG`] order.
static ALL: &[&dyn Rule] = &[
    &fsm::CancelledState,
    &fsm::NonPascalState,
    &fsm::InitialStateCount,
    &fsm::UnknownState,
    &fsm::OrphanState,
    &fsm::UnreachableState,
    &fsm::DuplicateTransition,
    &fsm::TerminalHasExit,
    &fsm::DeadEndState,
    &fsm::NoTerminal,
    &fsm::MalformedGuard,
    &fsm::UnboundedSelfLoop,
    &fsm::GuaranteeUnknown,
    &fsm::GuaranteeInitial,
    &fsm::GuaranteeTerminal,
    &fsm::GuaranteeGap,
    &fsm::GuaranteeSkip,
    &fsm::GuaranteeBack,
    &fsm::GuaranteeAside,
    &fsm::NoPathToTerminal,
    &fsm::UnboundedCycle,
    &fsm::IdempotencyUnstable,
    &fsm::IdempotencyOmitted,
    &fsm::EnforceActorsEmpty,
    &fsm::TooManyStates,
    &fsm::SlaMalformed,
    &fsm::MissingUiAliases,
    &fsm::EventNotVerb,
    &fsm::DialectMismatch,
    &entity::NameKeyedRelationship,
    &entity::RawIdColumn,
    &entity::MoneyAsNumber,
    &entity::PiiUnmarked,
    &entity::PiiUnmasked,
    &sync::ReplicatedConflict,
    &sync::EdgeConflict,
    &sync::FsmNeedsWorkflow,
    &page::CustomPageExtension,
    &page::DetailTemplateInNav,
    &page::OneTemplatePerEntity,
    &page::BlockPlacement,
    &page::UnknownBlockType,
    &page::TitleBlockInLayout,
    &page::EmptyPage,
    &page::EntityWithoutPage,
    &page::JobListUnresolved,
    &page::SpaEntry,
    &page::SpaUnsupportedFile,
    &page::SpaWithoutGrant,
    &seed::EmptyLane,
    &seed::DanglingRef,
    &seed::ForeignPrefix,
    &meta::SpecVersionUnsupported,
    &meta::EngineInTenantMode,
    &meta::SlugShape,
    &query::UnknownEntity,
    &query::UnknownField,
    &query::TypeMismatch,
    &query::WriteToBuiltin,
    &query::LedgerMutation,
    &query::UnboundedWrite,
    &query::UnboundedSelect,
    &query::ParamUnbound,
    &query::BuiltinInPagePosition,
    &query::PreferSelect,
    &view::UnknownView,
    &view::Arity,
    &view::RecursiveUse,
    &view::EachDepth,
    &view::UnusedParam,
    &view::NeverUsed,
    &script::GrantKind,
    &script::DuplicateName,
    &script::MissingSidecar,
    &script::PreferView,
    &script::UntypedProp,
    &effect::ScriptGrantMissing,
    &effect::ScriptGrantUnused,
    &effect::ScriptGrantTier,
    &effect::SetExpressionInBrowserPosition,
    &effect::FireWithPayload,
    &effect::TransitionInGuard,
    &effect::UnknownVerb,
    &effect::InferSchemaType,
    &effect::InferInto,
    &effect::InferTimeout,
    &effect::InferOverPii,
    &effect::InferRequiresEe,
    &fsm::InferFail,
    &binding::RollupMissingDelete,
    &binding::RollupMissingFieldChange,
    &binding::RollupConfigMismatch,
    &binding::UnknownField,
    &playbook::GateUnscoped,
    &playbook::StageUngated,
];
