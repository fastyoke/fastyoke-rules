// SPDX-FileCopyrightText: 2026 FastYoke, Inc.
// SPDX-License-Identifier: Apache-2.0

//! The rule catalogue: one id vocabulary, kebab-case and namespaced by
//! family, each rule with a default severity, a summary, a fix hint and a
//! public language-site path that motivates it.
//!
//! [`CATALOG`] is the single source of truth for what a rule is called and
//! how it is described; the implementations in [`crate::rules`] name their
//! entry here, and the error pages in [`crate::pages`] are generated from
//! it. Ids are stable API: renaming one is a major [`RULESET_VERSION`] bump,
//! and a retired id is never reused.

use std::fmt::Write as _;

use crate::report::Severity;

/// `MAJOR.MINOR`. Adding a rule or lowering a default severity is a minor
/// bump; renaming an id, raising a severity or changing a profile's
/// selection is a major bump.
pub const RULESET_VERSION: &str = "1.8";

/// Where a rule's implementation lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Home {
    /// This crate.
    Crate,
    /// The FastYoke server: the rule needs types this leaf crate does not
    /// have (the engine manifest validator, the emitted customer page), so
    /// the server implements it and this crate only catalogues it.
    Hub,
}

/// One catalogue entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RuleMeta {
    /// `family/name`.
    pub id: &'static str,
    /// `fsm`, `entity`, `page`, `seed`, `meta`, `docs`, `query`, `effect`,
    /// `binding`, `sync`.
    pub family: &'static str,
    /// The severity before a profile's overrides.
    pub default_severity: Severity,
    /// The ruleset version that introduced the rule.
    pub since: &'static str,
    /// A public language-site path (`/book/…`, `/reference/…`, or `/error/…`).
    pub doc_ref: &'static str,
    /// One sentence: what it checks.
    pub summary: &'static str,
    /// One sentence: how to fix it.
    pub fix: &'static str,
    /// Where it is implemented.
    pub home: Home,
}

/// Build a [`RuleMeta`] entry for [`CATALOG`] from positional literals:
/// id, family, [`Severity`] variant name, `doc_ref`, summary and fix.
///
/// Three forms: with a trailing `since "x.y"` for a rule added after 1.0;
/// with nothing trailing for a 1.0 rule implemented here
/// ([`Home::Crate`]); and with a trailing `hub` for a 1.0 rule the server
/// implements ([`Home::Hub`]).
macro_rules! rule {
    ($id:literal, $family:literal, $sev:ident, $doc:literal, $summary:literal, $fix:literal, since $since:literal) => {
        RuleMeta {
            id: $id,
            family: $family,
            default_severity: Severity::$sev,
            since: $since,
            doc_ref: $doc,
            summary: $summary,
            fix: $fix,
            home: Home::Crate,
        }
    };
    ($id:literal, $family:literal, $sev:ident, $doc:literal, $summary:literal, $fix:literal) => {
        RuleMeta {
            id: $id,
            family: $family,
            default_severity: Severity::$sev,
            since: "1.0",
            doc_ref: $doc,
            summary: $summary,
            fix: $fix,
            home: Home::Crate,
        }
    };
    ($id:literal, $family:literal, $sev:ident, $doc:literal, $summary:literal, $fix:literal, hub) => {
        RuleMeta {
            id: $id,
            family: $family,
            default_severity: Severity::$sev,
            since: "1.0",
            doc_ref: $doc,
            summary: $summary,
            fix: $fix,
            home: Home::Hub,
        }
    };
}

/// Every rule of the v1 catalogue, in family order.
pub const CATALOG: &[RuleMeta] = &[
    // ── fsm/* — one board, any dialect ──────────────────────────────────
    rule!("fsm/cancelled-state", "fsm", Error, "/book/workflows",
        "a state named `Cancelled` is declared or targeted",
        "remove the state; cancellation is the admin override, not a transition"),
    rule!("fsm/non-pascal-state", "fsm", Error, "/book/workflows",
        "a state name is not PascalCase",
        "rename the state (`InProgress`, not `in_progress`)"),
    rule!("fsm/initial-state-count", "fsm", Error, "/book/workflows",
        "a board declares no initial state, or more than one",
        "mark exactly one state `initial`"),
    rule!("fsm/unknown-state", "fsm", Error, "/book/workflows",
        "a transition's `from` or `to` names no declared state",
        "declare the state or fix the spelling"),
    rule!("fsm/orphan-state", "fsm", Error, "/book/workflows",
        "a declared state is neither initial nor named by any transition",
        "connect the state with a transition, or drop it"),
    rule!("fsm/unreachable-state", "fsm", Warning, "/book/workflows",
        "forward edges from the initial state never reach this state",
        "add a transition into it, or drop it"),
    rule!("fsm/duplicate-transition", "fsm", Error, "/book/workflows",
        "two transitions share `(from, event)`; first-match-wins would shadow the later one",
        "give the second transition another event, or merge the two"),
    rule!("fsm/terminal-has-exit", "fsm", Error, "/book/workflows",
        "a declared terminal state has an outgoing transition",
        "drop the transition, or un-declare the state as terminal"),
    rule!("fsm/dead-end-state", "fsm", Warning, "/book/workflows",
        "a non-terminal, non-initial state has no outgoing transition",
        "declare it terminal, or add a transition out of it"),
    rule!("fsm/no-terminal", "fsm", Warning, "/book/workflows",
        "the board declares no terminal state",
        "declare the state(s) a job ends in as terminal"),
    rule!("fsm/malformed-guard", "fsm", Error, "/reference/expressions",
        "a guard is not an object, or uses an operator outside the JSONLogic allowlist",
        "use the documented operators; a set-level guard is `count(…)` or `sum(…)`"),
    rule!("fsm/unbounded-self-loop", "fsm", Warning, "/book/workflows",
        "a self-loop has no guard; auto-firing may flood event_log",
        "add a guard such as `when retry_count < 3`"),
    rule!("fsm/guarantee-unknown", "fsm", Error, "/book/workflows",
        "a guarantee name is not a declared state",
        "declare the state, or take the name off the guarantee", since "1.2"),
    rule!("fsm/guarantee-initial", "fsm", Error, "/book/workflows",
        "a guarantee does not start at the initial state",
        "start the guarantee at the initial state", since "1.2"),
    rule!("fsm/guarantee-terminal", "fsm", Error, "/book/workflows",
        "a guarantee does not end on a terminal state",
        "end the guarantee on a terminal state", since "1.2"),
    rule!("fsm/guarantee-gap", "fsm", Error, "/book/workflows",
        "a consecutive pair on the guarantee has no transition",
        "add the transition for that step", since "1.2"),
    rule!("fsm/guarantee-skip", "fsm", Error, "/book/workflows",
        "a transition jumps forward along the guarantee",
        "Retarget the transition to the next guarantee state, or mark it aside.", since "1.2"),
    rule!("fsm/guarantee-back", "fsm", Error, "/book/workflows",
        "a transition moves backward along the guarantee",
        "Mark the transition aside, or remove it.", since "1.2"),
    rule!("fsm/guarantee-aside", "fsm", Error, "/book/workflows",
        "a transition leaves the guarantee or returns to it without aside",
        "Mark the transition aside.", since "1.2"),
    rule!("fsm/no-path-to-terminal", "fsm", Error, "/book/workflows",
        "a non-terminal state cannot reach a terminal while a guarantee is present",
        "Give the state a path to a terminal, or declare it terminal.", since "1.2"),
    rule!("fsm/unbounded-cycle", "fsm", Error, "/book/workflows",
        "unguarded edges form a cycle that can avoid every terminal while a guarantee is present",
        "Guard an edge of the cycle, or give it a path to a terminal.", since "1.2"),
    rule!("fsm/idempotency-unstable", "fsm", Error, "/book/workflows",
        "an idempotency atom changes on every retry",
        "Drop the date, datetime, or timestamp atom.", since "1.3"),
    rule!("fsm/idempotency-omitted", "fsm", Info, "/book/workflows",
        "a workflow names no retry key",
        "write idempotency job, event, client_key", since "1.6"),
    rule!("fsm/enforce-actors-empty", "fsm", Warning, "/book/workflows",
        "a workflow enforces actors but no transition names `by`",
        "add `by <Role>` to the transitions to restrict, or drop `enforce actors`", since "1.8"),
    rule!("fsm/too-many-states", "fsm", Error, "/book/workflows",
        "a board declares more than 50 states",
        "split the workflow, or fold states into a field"),
    rule!("fsm/sla-malformed", "fsm", Error, "/book/workflows",
        "an `sla` block has a zero threshold, sits on a terminal state, or names an action type the engine cannot enqueue",
        "fix the threshold, move the block, or use an enqueue-able action type"),
    rule!("fsm/missing-ui-aliases", "fsm", Warning, "/book/workflows",
        "the board has no display labels though its entity is not a job",
        "give the board `alias \"Singular\" \"Plural\"`"),
    rule!("fsm/event-not-verb", "fsm", Info, "/book/workflows",
        "an event name is not snake_case",
        "name events as snake_case verbs (`start`, `mark_paid`)"),
    rule!("fsm/dialect-mismatch", "fsm", Error, "/book/workflows",
        "the schema keys transitions as `event`/`on` or the initial state as `initial`, where the engine reads `event_type` and `initial_state`",
        "write the production dialect: `event_type`, `initial_state`"),
    rule!("fsm/infer-fail", "fsm", Error, "/reference/effects",
        "an infer fail state is missing, unknown, or leaves the guarantee without aside",
        "name a declared state: the next guarantee state, or mark the edge aside", since "1.4"),
    // ── entity/* — fields and relationships ────────────────────────────
    rule!("entity/name-keyed-relationship", "entity", Warning, "/book/entities-and-fields",
        "a related list or reference joins on a field that is not a relationship",
        "join on a `ref` field (`*_id`), not a name"),
    rule!("entity/raw-id-column", "entity", Warning, "/book/entities-and-fields",
        "a list column ends in `_id` with no relationship declared, so the cell shows a bare id",
        "declare the field `ref <Entity>` or show a named column"),
    rule!("entity/money-as-number", "entity", Info, "/reference/types",
        "a field keyed like money is typed `number` without a currency",
        "type it `money <CURRENCY>`"),
    rule!("entity/pii-unmarked", "entity", Info, "/book/entities-and-fields",
        "a field keyed like personal data is not marked `pii`",
        "add `pii` to the field"),
    rule!("entity/pii-unmasked", "entity", Error, "/book/entities-and-fields",
        "a pii field names no mask",
        "write mask except and the roles who may see it", since "1.7"),
    rule!("sync/replicated-conflict", "sync", Error, "/reference/grammar",
        "a replicated copy names a conflict other than lww",
        "write conflict lww; the cloud copy wins", since "1.5"),
    rule!("sync/edge-conflict", "sync", Error, "/reference/grammar",
        "an edge copy names a conflict the device cannot apply",
        "write conflict lww, fsm, or reject", since "1.5"),
    rule!("sync/fsm-needs-workflow", "sync", Error, "/reference/grammar",
        "conflict fsm is declared on an entity with no workflow",
        "add a workflow, or choose lww or reject", since "1.5"),
    // ── page/* — layouts, templates, navigation ────────────────────────
    rule!("page/custom-page-extension", "page", Error, "/book/pages",
        "a `custom` page lacks its extension binding, or another kind carries one",
        "give a custom page `ext_id` and `ext_page_path`; drop them elsewhere"),
    rule!("page/detail-template-in-nav", "page", Error, "/book/pages",
        "a detail template (a page bound to an entity) appears in the navigation",
        "list only list pages in `nav`"),
    rule!("page/one-template-per-entity", "page", Error, "/book/pages",
        "two detail templates are bound to one entity",
        "keep one detail page per entity"),
    rule!("page/block-placement", "page", Error, "/reference/blocks",
        "a block type is used on a page kind that cannot render it",
        "move the block to a page of the other kind, or use its counterpart"),
    rule!("page/unknown-block-type", "page", Warning, "/reference/blocks",
        "a block type is in neither renderer's vocabulary",
        "check the type; the generic block form accepts any type the renderers know"),
    rule!("page/title-block-in-layout", "page", Warning, "/book/pages",
        "a page opens with a heading and paragraph that repeat the app's name and tagline",
        "drop them; the workspace renders the app identity itself"),
    rule!("page/empty-page", "page", Warning, "/book/pages",
        "a page has no blocks",
        "add a block, or drop the page"),
    rule!("page/entity-without-page", "page", Info, "/book/pages",
        "no page renders this entity",
        "add a list or detail page for it, or accept the default pages"),
    rule!("page/job-list-unresolved", "page", Error, "/reference/blocks",
        "a job list names neither a schema id nor a schema name",
        "give the block `schema_name`"),
    rule!("page/spa-entry", "page", Error, "/book/single-page-app-pages",
        "an spa page's inlined directory has no `<dir>index.tsx`",
        "add the entry file; it default-exports the page component"),
    rule!("page/spa-unsupported-file", "page", Error, "/book/single-page-app-pages",
        "an spa page's directory holds a file that is not a .ts/.tsx source, or one outside the directory",
        "remove it; styles use the host's classes and assets are referenced by URL"),
    rule!("page/spa-without-grant", "page", Info, "/book/single-page-app-pages",
        "an spa page declares no `using sdk …` grant, so it gets no SDK client",
        "add `using sdk read` (or more) if the page reads or writes records"),
    // ── seed/* ─────────────────────────────────────────────────────────
    rule!("seed/empty-lane", "seed", Warning, "/book/seeds",
        "a non-terminal state has no seeded job on its board",
        "seed one job per lane so every lane renders"),
    rule!("seed/dangling-ref", "seed", Error, "/book/seeds",
        "a seed job or row references a record the seed does not declare",
        "name a seeded row, or seed the referenced record"),
    rule!("seed/foreign-prefix", "seed", Warning, "/book/seeds",
        "a seed value embeds another listing's seed prefix without a declared dependency",
        "declare `seed … requires <listing>` or drop the reference"),
    // ── meta/* and docs/* ──────────────────────────────────────────────
    rule!("meta/spec-version-unsupported", "meta", Error, "/reference/words",
        "the document's spec major is newer than this ruleset supports",
        "target spec 1.x"),
    rule!("meta/engine-in-tenant-mode", "meta", Error, "/reference/words",
        "an `engine` manifest is present under the tenant profile",
        "engine-backed apps ship through the super-admin export"),
    rule!("meta/slug-shape", "meta", Error, "/book/a-complete-app",
        "the slug is not bare kebab-case (no `fastyoke.` prefix)",
        "write the slug as `bike-shop`; the catalogue id derives `fastyoke.bike-shop`"),
    rule!("meta/engine-manifest", "meta", Error, "/reference/words",
        "the engine manifest fails its validator",
        "fix the named table, column, endpoint or module", hub),
    rule!("docs/phase-number-in-customer-docs", "docs", Error, "/book/what-the-language-will-not-do",
        "the emitted customer page names an internal phase or a private path",
        "name the feature, never the phase", hub),
    // ── query/* — declared queries and statement-shaped effects ────────
    rule!("query/unknown-entity", "query", Error, "/book/queries",
        "a query or write names an entity the app does not declare",
        "declare the entity, or fix the name"),
    rule!("query/unknown-field", "query", Error, "/book/queries",
        "a projection, predicate, assignment, grouping or order names a field the entity does not declare",
        "declare the field, or fix the name"),
    rule!("query/type-mismatch", "query", Error, "/reference/types",
        "a literal is compared or assigned against a field of another type",
        "use a value of the field's type"),
    rule!("query/write-to-builtin", "query", Error, "/book/queries",
        "an effect writes to `jobs`, `event_log` or `fsm_schemas`",
        "write to an entity; the ledgers are append-only and engine-owned"),
    rule!("query/ledger-mutation", "query", Error, "/book/entities-and-fields",
        "an update or delete targets a `ledger`-kind entity",
        "append to a ledger; never update or delete its rows"),
    rule!("query/unbounded-write", "query", Error, "/reference/effects",
        "an update or delete has no `where`",
        "add a `where` predicate"),
    rule!("query/unbounded-select", "query", Warning, "/book/queries",
        "a query in a list or related position has no `limit`",
        "add `limit`"),
    rule!("query/param-unbound", "query", Error, "/reference/queries",
        "a query parameter has no binding at its use site, or a binding names no declared parameter",
        "pass every declared parameter, and only those"),
    rule!("query/builtin-in-page-position", "query", Warning, "/book/queries",
        "a built-in source is read from a page position",
        "prefer an entity; a built-in read from a page is allowed but reviewed"),
    rule!("query/prefer-select", "query", Info, "/reference/queries",
        "a `dal { … }` literal could be written as `select …`",
        "write the sugar"),
    // ── view/* — declared views and their mounts ───────────────────────
    rule!("view/unknown-view", "view", Error, "/book/views",
        "a `use` names no declared view",
        "declare the view, or fix the name"),
    rule!("view/arity", "view", Error, "/book/views",
        "a `use` passes arguments that do not match the view's parameters",
        "pass every parameter by name or position, and only those"),
    rule!("view/recursive-use", "view", Error, "/book/views",
        "a view mounts itself through a chain of `use`s",
        "break the cycle; a view cannot contain itself"),
    rule!("view/each-depth", "view", Warning, "/book/views",
        "an `each` is nested more than two deep",
        "declare a query with a join and iterate its rows once"),
    rule!("view/unused-param", "view", Info, "/book/views",
        "a view parameter is never read by an element",
        "drop the parameter, or bind it to an element"),
    rule!("view/never-used", "view", Info, "/book/views",
        "a view is declared but nothing mounts it",
        "mount it with `use`, or drop it"),
    // ── effect/* — scripts, grants and browser positions ───────────────
    rule!("script/grant-kind", "script", Error, "/reference/scripts",
        "a component carries `using db`, or another kind carries `using sdk`",
        "a component's grant is `using sdk …`; every other kind takes `using db …`"),
    rule!("script/duplicate-name", "script", Error, "/book/components",
        "a component and a view share a name; `use` resolves one namespace",
        "rename one of them"),
    rule!("script/missing-sidecar", "script", Error, "/book/components",
        "a component names a sidecar but carries no source, so the install cannot build it",
        "inline the sidecar (the CLI, `yokec` and the Studio do this before install)"),
    rule!("style/prefer-view", "style", Info, "/book/views",
        "a component with no grant and no state hooks is a projection a `view` expresses without code",
        "write it as a `view` over the same props, or keep it if it holds state the heuristic missed"),
    rule!("style/untyped-prop", "style", Info, "/book/components",
        "a component prop is `json`, so nothing checks what a `use` passes",
        "type the prop with a field type or an entity"),
    rule!("effect/script-grant-missing", "effect", Error, "/book/scripts-and-grants",
        "a script's source uses `db.` but its declaration has no `using db …` grant",
        "declare `using db read` (and `write` or `fsm` as used)"),
    rule!("effect/script-grant-unused", "effect", Warning, "/book/scripts-and-grants",
        "a declared grant names a capability the script's source never uses",
        "drop the unused grant"),
    rule!("effect/script-grant-tier", "effect", Error, "/book/scripts-and-grants",
        "a `write` or `fsm` grant needs the Team tier; `read` needs Pro",
        "upgrade the tenant, or drop the grant"),
    rule!("effect/set-expression-in-browser-position", "effect", Error, "/reference/expressions",
        "a set-level construct sits in `visible_when`, `enabled_when` or `visible_if`, which the browser evaluates",
        "compute it in a `stat` or a `computed` field and reference the value"),
    rule!("effect/fire-with-payload", "effect", Error, "/reference/effects",
        "a `do transition` carries a payload; the engine takes none",
        "drop the payload"),
    rule!("effect/transition-in-guard", "effect", Error, "/book/workflows",
        "an effect is placed where only a predicate may run",
        "move the effect to a transition"),
    rule!("effect/unknown-verb", "effect", Error, "/reference/effects",
        "an action type has no row in the effect table",
        "use a known action type"),
    rule!("effect/infer-schema-type", "effect", Error, "/reference/effects",
        "an infer schema field is ref, computed, or file",
        "use a closed field type the model can return", since "1.4"),
    rule!("effect/infer-into", "effect", Error, "/reference/effects",
        "an infer from or into name is not a field, or the field's type does not accept the schema",
        "name a field of this entity whose type accepts the schema field", since "1.4"),
    rule!("effect/infer-timeout", "effect", Error, "/reference/effects",
        "an infer action has no timeout",
        "add timeout with a duration greater than zero", since "1.4"),
    rule!("effect/infer-over-pii", "effect", Error, "/reference/effects",
        "an infer from list names a pii field",
        "drop the pii field from the from list", since "1.4"),
    rule!("effect/infer-requires-ee", "effect", Error, "/reference/effects",
        "an infer action calls a hosted model and the tenant is not entitled",
        "remove the model call, or run it on an entitled tenant", since "1.4"),
    // ── binding/* — primitive bindings ──────────────────────────────────
    rule!("binding/rollup-missing-delete", "binding", Warning, "/book/entities-and-fields",
        "a rollup recomputes when a child row is created but not when one is deleted",
        "add an on_record_delete trigger on the child entity with the same config",
        since "1.1"),
    rule!("binding/rollup-missing-field-change", "binding", Warning, "/book/entities-and-fields",
        "a rollup reads a child field (its aggregated field or a `where` field) that no on_field_change trigger watches",
        "add an on_field_change trigger for that field with the same config",
        since "1.1"),
    rule!("binding/rollup-config-mismatch", "binding", Error, "/book/entities-and-fields",
        "bindings named as one rollup (`rollup:<entity>.<field>:…`) carry different configs",
        "give every binding of the rollup the same config, or rename the odd one out",
        since "1.1"),
    rule!("binding/unknown-field", "binding", Warning, "/book/entities-and-fields",
        "a binding's trigger or config names a field its entity does not declare (payloads are schemaless, so a deliberately hidden counter is legitimate; a typo is not)",
        "declare the field, or name one the entity has",
        since "1.1"),
    // ── playbook/* — Playbook overlays (`catalog { kind playbook }`) ──────
    rule!("playbook/gate-unscoped", "playbook", Error, "/book/workflows",
        "a Playbook gate condition counts records without limiting them to this run",
        "add `playbook_run_id == this` to the condition (over a built-in, a column bound from `this`)",
        since "1.7"),
    rule!("playbook/stage-ungated", "playbook", Error, "/book/workflows",
        "a Playbook has no run board (the six stages, or its own stages on its `<slug>_run` entity), or one of its forward stages has no related-record gate",
        "declare the run board (Scoping through Closed, or your own stages in order on the run entity) and give each forward transition a `when` over this run's records",
        since "1.7"),
];

/// The catalogue entry of `id`.
#[must_use]
pub fn lookup(id: &str) -> Option<&'static RuleMeta> {
    CATALOG.iter().find(|m| m.id == id)
}

/// The catalogue as Markdown rows, for the generated guide appendix.
#[must_use]
pub fn markdown_table() -> String {
    let mut out =
        String::from("| Id | Severity | Checks | Fix | Reference |\n|---|---|---|---|---|\n");
    for m in CATALOG {
        // Writing into a String cannot fail; the result is dropped rather
        // than unwrapped (the crate denies `unwrap_used`).
        let _ = writeln!(
            out,
            "| `{}` | {} | {} | {} | {} |",
            m.id,
            m.default_severity.as_str(),
            m.summary,
            m.fix,
            m.doc_ref
        );
    }
    out
}

#[cfg(test)]
mod tests {
    #[cfg(fastyoke_monorepo)]
    use super::CATALOG;
    use super::RULESET_VERSION;

    /// The language site publishes this literal in its version manifest.
    /// `fastyoke-lang` is a leaf and does not read [`RULESET_VERSION`], so the
    /// two stay aligned here.
    #[test]
    fn ruleset_version_matches_the_language_site_literal() {
        assert_eq!(RULESET_VERSION, "1.8");
    }

    /// The hand-written stability page states the ruleset version in its
    /// heading and first sentence; a bump has to update both.
    #[cfg(fastyoke_monorepo)]
    #[test]
    fn stability_page_states_the_ruleset_version() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../web/content-lang/stability.md");
        let page = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(
            page.contains(&format!("## Ruleset {RULESET_VERSION}\n")),
            "heading"
        );
        assert!(
            page.contains(&format!("The ruleset is {RULESET_VERSION}. ")),
            "first sentence"
        );
    }

    #[cfg(fastyoke_monorepo)]
    /// A non-empty `doc_ref` is a page on the language site, and that page exists.
    #[test]
    fn doc_refs_are_public_pages() {
        for meta in CATALOG {
            if meta.doc_ref.is_empty() {
                continue;
            }
            let public = meta.doc_ref.starts_with("/book/")
                || meta.doc_ref.starts_with("/reference/")
                || meta.doc_ref.starts_with("/error/");
            assert!(
                public,
                "{} doc_ref {} is not a public page",
                meta.id, meta.doc_ref
            );
            let rel = meta.doc_ref.strip_prefix('/').unwrap_or(meta.doc_ref);
            let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../web/content-lang")
                .join(format!("{rel}.md"));
            assert!(
                path.is_file(),
                "{} doc_ref {} is missing ({})",
                meta.id,
                meta.doc_ref,
                path.display()
            );
        }
    }
}
