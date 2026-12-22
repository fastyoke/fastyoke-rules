// SPDX-FileCopyrightText: 2026 FastYoke, Inc.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! `entity/*` — fields and relationships. These need declared entities; a
//! document without them yields nothing.

use serde_json::Value;

use super::{finding, Rule};
use crate::input::{Block, RuleInput};
use crate::report::{Finding, Subject};

/// Every block that can name an entity field: each page's blocks (nested
/// ones included) followed by each contribution's blocks.
fn blocks_of(input: &RuleInput) -> impl Iterator<Item = &Block> {
    input
        .pages
        .iter()
        .flat_map(|p| p.blocks.iter())
        .chain(input.contributions.iter().flat_map(|c| c.blocks.iter()))
}

/// A related list or reference joining on a field that is not a
/// relationship.
#[derive(Debug)]
pub struct NameKeyedRelationship;
impl Rule for NameKeyedRelationship {
    fn id(&self) -> &'static str {
        "entity/name-keyed-relationship"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for block in blocks_of(input) {
            let (entity_key, field_key) = match block.block_type.as_str() {
                "entity_related_list" => ("related_entity_name", "filter_field"),
                "entity_ref" => ("entity_name", "field"),
                _ => continue,
            };
            let (Some(entity), Some(field)) = (
                block.config.get(entity_key).and_then(Value::as_str),
                block.config.get(field_key).and_then(Value::as_str),
            ) else {
                continue;
            };
            let Some(decl) = input.entity(entity) else {
                continue;
            };
            let Some(f) = decl.fields.iter().find(|f| f.key == field) else {
                continue;
            };
            if f.field_type != "relationship" {
                out.push(finding(
                    self,
                    format!("{}/config/{field_key}", block.path),
                    Some(Subject::new("block", block.id.clone().unwrap_or_default())),
                    format!(
                        "'{field}' on '{entity}' is a {} field, not a relationship",
                        f.field_type
                    ),
                ));
            }
        }
    }
}

/// A list column ending in `_id` with no relationship behind it.
#[derive(Debug)]
pub struct RawIdColumn;
impl Rule for RawIdColumn {
    fn id(&self) -> &'static str {
        "entity/raw-id-column"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for block in blocks_of(input) {
            if block.block_type != "entity_list" {
                continue;
            }
            let Some(entity) = block.config.get("entity_name").and_then(Value::as_str) else {
                continue;
            };
            let Some(decl) = input.entity(entity) else {
                continue;
            };
            for (i, column) in block
                .config
                .get("columns")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .enumerate()
            {
                let Some(name) = column.as_str() else {
                    continue;
                };
                if !name.ends_with("_id") {
                    continue;
                }
                let declared_relationship = decl
                    .fields
                    .iter()
                    .any(|f| f.key == name && f.field_type == "relationship");
                if !declared_relationship {
                    out.push(finding(
                        self,
                        format!("{}/config/columns/{i}", block.path),
                        Some(Subject::new("block", block.id.clone().unwrap_or_default())),
                        format!("column '{name}' on '{entity}' shows a bare id"),
                    ));
                }
            }
        }
    }
}

/// Field-key words that suggest a monetary amount, for
/// `entity/money-as-number`.
const MONEY_KEYS: &[&str] = &["amount", "total", "price", "balance", "subtotal"];
/// Field-key words that suggest personal data, for `entity/pii-unmarked`.
const PII_KEYS: &[&str] = &["email", "phone", "ssn", "dob"];

/// Whether `key` is one of `names` or ends in `_<name>` for one of them
/// (`order_total` matches `total`; `totality` does not). Case-sensitive.
fn key_matches(key: &str, names: &[&str]) -> bool {
    names
        .iter()
        .any(|n| key == *n || key.ends_with(&format!("_{n}")))
}

/// A money-like field typed `number`.
#[derive(Debug)]
pub struct MoneyAsNumber;
impl Rule for MoneyAsNumber {
    fn id(&self) -> &'static str {
        "entity/money-as-number"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for entity in &input.entities {
            for (i, f) in entity.fields.iter().enumerate() {
                if f.field_type == "number"
                    && f.currency.is_none()
                    && key_matches(&f.key, MONEY_KEYS)
                {
                    out.push(finding(
                        self,
                        format!("/entities/{}/fields/{i}", entity.index),
                        Some(Subject::new("field", format!("{}.{}", entity.name, f.key))),
                        format!(
                            "'{}.{}' looks like money but is typed number",
                            entity.name, f.key
                        ),
                    ));
                }
            }
        }
    }
}

/// A personal-data field not marked `pii`.
#[derive(Debug)]
pub struct PiiUnmarked;
impl Rule for PiiUnmarked {
    fn id(&self) -> &'static str {
        "entity/pii-unmarked"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for entity in &input.entities {
            for (i, f) in entity.fields.iter().enumerate() {
                if !f.is_pii && key_matches(&f.key, PII_KEYS) {
                    out.push(finding(
                        self,
                        format!("/entities/{}/fields/{i}", entity.index),
                        Some(Subject::new("field", format!("{}.{}", entity.name, f.key))),
                        format!(
                            "'{}.{}' looks like personal data but is not marked pii",
                            entity.name, f.key
                        ),
                    ));
                }
            }
        }
    }
}

/// A `pii` field with no `mask except` list.
#[derive(Debug)]
pub struct PiiUnmasked;
impl Rule for PiiUnmasked {
    fn id(&self) -> &'static str {
        "entity/pii-unmasked"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for entity in &input.entities {
            for (i, field) in entity.fields.iter().enumerate() {
                if field.is_pii && field.mask_except.is_empty() {
                    out.push(finding(
                        self,
                        format!("/entities/{}/fields/{i}", entity.index),
                        Some(Subject::new(
                            "field",
                            format!("{}.{}", entity.name, field.key),
                        )),
                        format!("`{}.{}` is pii and has no mask", entity.name, field.key),
                    ));
                }
            }
        }
    }
}
