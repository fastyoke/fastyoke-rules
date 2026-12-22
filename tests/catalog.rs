// SPDX-FileCopyrightText: 2026 FastYoke, Inc.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! The catalogue is the contract: every implemented rule is listed, every
//! listed crate rule is implemented, ids are well-formed and unique.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeSet;

use fastyoke_rules::catalog::{Home, CATALOG};
use fastyoke_rules::rules;

#[test]
fn every_catalogue_rule_is_implemented_and_vice_versa() {
    let implemented: BTreeSet<&str> = rules::all().iter().map(|r| r.id()).collect();
    let listed: BTreeSet<&str> = CATALOG
        .iter()
        .filter(|m| m.home == Home::Crate)
        .map(|m| m.id)
        .collect();
    let missing: Vec<&&str> = listed.difference(&implemented).collect();
    let extra: Vec<&&str> = implemented.difference(&listed).collect();
    assert!(
        missing.is_empty(),
        "catalogue rules without an implementation: {missing:?}"
    );
    assert!(
        extra.is_empty(),
        "implemented rules missing from the catalogue: {extra:?}"
    );
}

#[test]
fn ids_are_kebab_case_family_prefixed_and_unique() {
    let mut seen = BTreeSet::new();
    for m in CATALOG {
        let (family, name) =
            m.id.split_once('/')
                .unwrap_or_else(|| panic!("{}: no family", m.id));
        assert_eq!(family, m.family, "{}", m.id);
        assert!(
            name.chars().all(|c| c.is_ascii_lowercase() || c == '-'),
            "{}: not kebab-case",
            m.id
        );
        assert!(seen.insert(m.id), "{}: duplicate id", m.id);
        assert!(
            !m.summary.is_empty() && !m.fix.is_empty(),
            "{}: empty prose",
            m.id
        );
    }
}

#[test]
fn every_rule_has_its_catalogue_meta() {
    for rule in rules::all() {
        assert_eq!(
            rule.meta().id,
            rule.id(),
            "{} resolves to its own entry",
            rule.id()
        );
    }
}

#[test]
fn the_markdown_table_lists_every_rule() {
    let table = fastyoke_rules::catalog::markdown_table();
    for m in CATALOG {
        assert!(table.contains(m.id), "{} missing from the table", m.id);
    }
}
