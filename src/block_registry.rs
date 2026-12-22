// SPDX-FileCopyrightText: 2026 FastYoke, Inc.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Which page kind renders which block.
//!
//! FastYoke's two workspace renderers (the list page and the detail
//! template) each recognize a fixed vocabulary of block types. This table
//! names both vocabularies; a JSON copy of it is shared with the renderers,
//! and tests on both sides keep the table and the renderers equal.
//! `page/block-placement` and `page/unknown-block-type` read it.

/// Where a block renders.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    /// The list-page renderer only.
    List,
    /// The detail-template renderer only.
    Detail,
    /// Both renderers (the containers, and the blocks both switch on).
    Both,
}

/// Block types the list-page renderer switches on.
pub const LIST_BLOCKS: &[&str] = &[
    "action_button",
    "availability_calendar",
    "badge",
    "booking_portal_link",
    "breadcrumbs",
    "captable_grant_documents",
    "captable_overview",
    "captable_table",
    "client_portal_settings",
    "each",
    "entity_card",
    "entity_field",
    "entity_list",
    "external_launch",
    "fleet_map",
    "fsm_dashboard",
    "heading",
    "image",
    "inspector_config",
    "context_panel_config",
    "job_list",
    "lease_accounting_disclosures",
    "link",
    "paragraph",
    "payroll_review",
    "pos_dashboard",
    "pos_inventory_settings",
    "pos_locations",
    "pos_loyalty_program",
    "pos_print_feed",
    "pos_processing",
    "pos_tax_config",
    "pos_transfers",
    "roster_grid",
    "selected_record",
    "service_report",
    "shift_claims",
    "shift_time_setup",
    "signature_view",
    "staff_access",
    "stat",
    "tab_container",
    "template_updates",
    "text",
    "timeline",
    "view",
    "workflow_overview",
    "xero_payroll",
];

/// Block types the detail-template renderer switches on.
pub const DETAIL_BLOCKS: &[&str] = &[
    "action_button",
    "badge",
    "columns",
    "convert_action",
    "cross_app_action",
    "cross_app_history",
    "document_viewer",
    "dood_grid",
    "each",
    "entity_field",
    "entity_file_preview",
    "entity_job_list",
    "entity_notes",
    "entity_ref",
    "entity_related_list",
    "esign_request",
    "export_button",
    "heading",
    "line_item_editor",
    "link",
    "location_picker",
    "multi_select",
    "order_payment",
    "paragraph",
    "record_compare",
    "review_due_badge",
    "route_map",
    "row",
    "script_import",
    "section",
    "staffing_floor",
    "stripboard",
    "text",
    "turn_by_turn",
    "view",
];

/// The container blocks: both renderers hand them to the shared container
/// renderer before their own switch, so they are valid on either page
/// kind. (The language's `stat` position is a list-page block, not one of
/// these.)
pub const BOTH_BLOCKS: &[&str] = &[
    "accordion",
    "calendar",
    "card",
    "card_grid",
    "chart",
    "columns",
    "data_grid",
    "foresight_sim",
    "form",
    "form_field",
    "split_pane",
    "stat_strip",
    "tabs",
];

/// Where `block_type` renders, or `None` for a type no renderer knows.
#[must_use]
pub fn placement(block_type: &str) -> Option<Placement> {
    let list = LIST_BLOCKS.contains(&block_type);
    let detail = DETAIL_BLOCKS.contains(&block_type);
    if BOTH_BLOCKS.contains(&block_type) || (list && detail) {
        Some(Placement::Both)
    } else if list {
        Some(Placement::List)
    } else if detail {
        Some(Placement::Detail)
    } else {
        None
    }
}

/// Whether a block of `block_type` renders on a page of `page_kind`
/// (`list_page`, `detail_template`; any other kind accepts everything).
#[must_use]
pub fn renders_on(block_type: &str, page_kind: &str) -> Option<bool> {
    // A page kind the registry does not know (a custom page) accepts
    // everything, so each placement only rules out its opposite kind.
    Some(match placement(block_type)? {
        Placement::Both => true,
        Placement::List => page_kind != "detail_template",
        Placement::Detail => page_kind != "list_page",
    })
}

/// The registry as JSON (`{ "<type>": "list" | "detail" | "both" }`), the
/// shape `packages/lang/block-registry.json` carries.
#[must_use]
pub fn as_json() -> serde_json::Value {
    let mut map = serde_json::Map::new();
    for (types, name) in [
        (LIST_BLOCKS, "list"),
        (DETAIL_BLOCKS, "detail"),
        (BOTH_BLOCKS, "both"),
    ] {
        for t in types {
            // A type listed under two placements — or already recorded as
            // both — is "both"; otherwise it takes the list it appears in.
            let entry = match (map.get(*t).and_then(serde_json::Value::as_str), name) {
                (Some("list"), "detail") | (Some("detail"), "list") | (Some("both"), _) => "both",
                _ => name,
            };
            map.insert((*t).to_owned(), serde_json::Value::String(entry.to_owned()));
        }
    }
    serde_json::Value::Object(map)
}

#[cfg(test)]
#[allow(clippy::indexing_slicing)]
mod tests {
    use super::*;

    #[test]
    fn placements() {
        assert_eq!(placement("job_list"), Some(Placement::List));
        assert_eq!(placement("entity_related_list"), Some(Placement::Detail));
        assert_eq!(
            placement("heading"),
            Some(Placement::Both),
            "both switch on it"
        );
        assert_eq!(placement("chart"), Some(Placement::Both));
        assert_eq!(placement("no_such_block"), None);
    }

    #[test]
    fn renders_on_the_right_kind() {
        assert_eq!(renders_on("job_list", "list_page"), Some(true));
        assert_eq!(renders_on("job_list", "detail_template"), Some(false));
        assert_eq!(renders_on("entity_job_list", "list_page"), Some(false));
        assert_eq!(
            renders_on("section", "custom"),
            Some(true),
            "other kinds accept everything"
        );
        assert_eq!(renders_on("no_such_block", "list_page"), None);
    }

    #[test]
    fn json_marks_shared_types_as_both() {
        let json = as_json();
        assert_eq!(json["heading"], "both");
        assert_eq!(json["job_list"], "list");
        assert_eq!(json["entity_notes"], "detail");
    }

    #[cfg(fastyoke_monorepo)]
    /// The shared JSON copy the renderers derive from is this table. It is
    /// generated from this crate and checked against the renderers on the
    /// frontend side, so a block added to a renderer lands here through it.
    #[test]
    #[allow(clippy::expect_used)]
    fn matches_the_shared_registry_json() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../packages/lang/block-registry.json"
        );
        let text = std::fs::read_to_string(path).expect("packages/lang/block-registry.json exists");
        let committed: serde_json::Value = serde_json::from_str(&text).expect("registry JSON");
        assert_eq!(
            as_json(),
            committed,
            "block_registry.rs and packages/lang/block-registry.json differ; \
             run `node cli/scripts/gen-block-registry.mjs` and mirror the change here"
        );
    }
}
