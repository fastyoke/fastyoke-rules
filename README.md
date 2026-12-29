# fastyoke-rules: the Yoke ruleset

**One executable lint catalogue for Yoke apps and FSM workflow schemas.**
Every editor, command-line tool and server that checks a Yoke document runs
this crate, so a document gets the same findings wherever it is checked.

[![crates.io](https://img.shields.io/crates/v/fastyoke-rules.svg)](https://crates.io/crates/fastyoke-rules)
[![docs.rs](https://docs.rs/fastyoke-rules/badge.svg)](https://docs.rs/fastyoke-rules)
[![license: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](https://github.com/fastyoke/fastyoke-rules/blob/main/README.md#license)

```toml
[dependencies]
fastyoke-rules = "0.1"
```

## What it checks

About 90 rules in a dozen families. Each has a stable id, a default
severity, a one-line summary and a suggested fix; [`CATALOG`] lists them all.

| Family | Sample rule ids |
|---|---|
| `fsm/*` | `fsm/unknown-state`, `fsm/orphan-state`, `fsm/unreachable-state`, `fsm/duplicate-transition`, `fsm/terminal-has-exit`, `fsm/dead-end-state`, `fsm/malformed-guard`, `fsm/unbounded-self-loop` |
| `effect/*` | `effect/unknown-verb`, `effect/transition-in-guard`, `effect/script-grant-missing` |
| `page/*` | `page/unknown-block-type`, `page/empty-page`, `page/entity-without-page` |
| `query/*` | `query/unknown-entity`, `query/unknown-field`, `query/type-mismatch`, `query/unbounded-write` |
| `view/*` | `view/unknown-view`, `view/arity`, `view/recursive-use` |
| `entity/*` | `entity/money-as-number`, `entity/pii-unmarked`, `entity/pii-unmasked` |
| `binding/*`, `script/*`, `seed/*`, `sync/*`, `meta/*`, `style/*` | `binding/unknown-field`, `script/duplicate-name`, `seed/dangling-ref`, `sync/edge-conflict`, `meta/slug-shape`, `style/prefer-view` |

## Static only

No rule evaluates a guard, a script or a query, and the crate touches no
database or network. It depends on `serde` and `serde_json` only. Findings
are a pure function of the document and the [`Profile`], so the same input
always gives the same, sorted report.

## Two ways in

**A whole Yoke app**, as the compiled JSON document that
[`fastyoke-lang`](https://crates.io/crates/fastyoke-lang) emits:
[`lint_compiled`] (or [`from_compiled`] then [`lint`]). To lint Yoke source
directly and get findings with source spans, use `fastyoke_lang::lint`.

**A single FSM workflow schema**, as JSON: [`from_schema_json`] then
[`lint`] with [`Profile::Schema`], which runs the `fsm/*` family only.

```rust
use fastyoke_rules::{from_schema_json, lint, Profile, Severity};
use serde_json::json;

let schema = json!({
    "entity_name": "Order",
    "initial_state": "Placed",
    "terminal_states": ["Delivered"],
    "states": ["Placed", "Shipped", "Delivered", "Lost"],
    "transitions": [
        { "event_type": "ship",    "from": "Placed",  "to": "Shipped" },
        { "event_type": "deliver", "from": "Shipped", "to": "Delivered" }
    ]
});

let report = lint(&from_schema_json(&schema), Profile::Schema);

// `Lost` has no transition in or out.
assert!(report.findings.iter().any(|f| f.message.contains("Lost")));

for f in &report.findings {
    println!("{:7} {:28} {}  {}", f.severity.as_str(), f.rule, f.path, f.message);
}
let blocking = report.findings.iter().any(|f| f.severity == Severity::Error);
# let _ = blocking;
```

## Profiles

A [`Profile`] selects the rules that apply and may lower their severity
(never raise it). `Tenant` runs everything at its default severity; `Cli` is
for a source file being edited; `Draft` turns most errors into warnings
while a visual editor is mid-change; `Schema` runs only `fsm/*`.

## Versioning

[`RULESET_VERSION`] is stamped on every [`Report`], and each rule records
the ruleset version that introduced it in `RuleMeta::since`, so a consumer
can tell which findings a newer ruleset added.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](https://github.com/fastyoke/fastyoke-rules/blob/main/LICENSE-APACHE))
- MIT license ([LICENSE-MIT](https://github.com/fastyoke/fastyoke-rules/blob/main/LICENSE-MIT))

at your option.

If you pass it on under the Apache License, keep the text of
[NOTICE.md](https://github.com/fastyoke/fastyoke-rules/blob/main/NOTICE.md) with it, as section 4 of that license asks.

[`CATALOG`]: https://docs.rs/fastyoke-rules/latest/fastyoke_rules/catalog/constant.CATALOG.html
[`KNOWN_JSONLOGIC_OPERATORS`]: https://docs.rs/fastyoke-rules/latest/fastyoke_rules/constant.KNOWN_JSONLOGIC_OPERATORS.html
[`Profile`]: https://docs.rs/fastyoke-rules/latest/fastyoke_rules/profile/enum.Profile.html
[`Profile::Schema`]: https://docs.rs/fastyoke-rules/latest/fastyoke_rules/profile/enum.Profile.html#variant.Schema
[`lint`]: https://docs.rs/fastyoke-rules/latest/fastyoke_rules/fn.lint.html
[`lint_compiled`]: https://docs.rs/fastyoke-rules/latest/fastyoke_rules/fn.lint_compiled.html
[`from_compiled`]: https://docs.rs/fastyoke-rules/latest/fastyoke_rules/input/fn.from_compiled.html
[`from_schema_json`]: https://docs.rs/fastyoke-rules/latest/fastyoke_rules/input/fn.from_schema_json.html
[`Report`]: https://docs.rs/fastyoke-rules/latest/fastyoke_rules/report/struct.Report.html
[`RULESET_VERSION`]: https://docs.rs/fastyoke-rules/latest/fastyoke_rules/catalog/constant.RULESET_VERSION.html
