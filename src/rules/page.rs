// SPDX-FileCopyrightText: 2026 FastYoke, Inc.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! `page/*` — layouts, templates, navigation, and `spa` pages. Block
//! placement questions go through [`crate::block_registry`].

use std::collections::BTreeMap;

use serde_json::Value;

use super::{finding, Rule};
use crate::block_registry::{placement, renders_on, Placement};
use crate::input::{Block, Page, RuleInput};
use crate::report::{Finding, Subject};

// The finding constructor takes an `Option<Subject>`; these helpers hand
// one back ready to pass straight through.
/// The finding subject for `page`, by slug.
#[allow(clippy::unnecessary_wraps)]
fn page_subject(page: &Page) -> Option<Subject> {
    Some(Subject::new("page", page.slug.clone()))
}

/// The finding subject for `block`, by compiled id; empty when the block
/// carries none.
#[allow(clippy::unnecessary_wraps)]
fn block_subject(block: &Block) -> Option<Subject> {
    Some(Subject::new("block", block.id.clone().unwrap_or_default()))
}

/// A custom page without its extension, or another kind with one.
#[derive(Debug)]
pub struct CustomPageExtension;
impl Rule for CustomPageExtension {
    fn id(&self) -> &'static str {
        "page/custom-page-extension"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for page in &input.pages {
            let bound = page.has_ext_id && page.has_ext_page_path;
            if page.kind == "custom" && !bound {
                out.push(finding(
                    self,
                    page.path(),
                    page_subject(page),
                    format!(
                        "custom page '{}' requires ext_id and ext_page_path",
                        page.slug
                    ),
                ));
            } else if page.kind == "spa" && page.spa_dir.is_none() {
                out.push(finding(
                    self,
                    page.path(),
                    page_subject(page),
                    format!("spa page '{}' requires spa_dir", page.slug),
                ));
            } else if page.kind != "spa" && page.spa_dir.is_some() {
                out.push(finding(
                    self,
                    page.path(),
                    page_subject(page),
                    format!("page '{}': spa_dir is only valid on spa pages", page.slug),
                ));
            } else if page.kind == "spa" && (page.has_ext_id || page.has_ext_page_path) {
                out.push(finding(
                    self,
                    page.path(),
                    page_subject(page),
                    format!(
                        "spa page '{}': ext_id/ext_page_path are derived from spa_dir, not authored",
                        page.slug
                    ),
                ));
            } else if page.kind != "custom" && (page.has_ext_id || page.has_ext_page_path) {
                out.push(finding(
                    self,
                    page.path(),
                    page_subject(page),
                    format!(
                        "page '{}': ext_id/ext_page_path are only valid on custom pages",
                        page.slug
                    ),
                ));
            }
        }
    }
}

/// A detail template in the navigation.
#[derive(Debug)]
pub struct DetailTemplateInNav;
impl Rule for DetailTemplateInNav {
    fn id(&self) -> &'static str {
        "page/detail-template-in-nav"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for (i, slug) in input.nav.iter().enumerate() {
            let is_detail = input
                .pages
                .iter()
                .any(|p| &p.slug == slug && p.kind == "detail_template");
            if is_detail {
                out.push(finding(
                    self,
                    format!("/navigation/{i}"),
                    Some(Subject::new("nav", slug.clone())),
                    format!("detail template '{slug}' is listed in the navigation"),
                ));
            }
        }
    }
}

/// Two detail templates for one entity.
#[derive(Debug)]
pub struct OneTemplatePerEntity;
impl Rule for OneTemplatePerEntity {
    fn id(&self) -> &'static str {
        "page/one-template-per-entity"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        let mut seen: BTreeMap<&str, &Page> = BTreeMap::new();
        for page in &input.pages {
            if page.kind != "detail_template" {
                continue;
            }
            let Some(entity) = page.entity_name.as_deref() else {
                continue;
            };
            if let Some(first) = seen.get(entity) {
                out.push(finding(
                    self,
                    page.path(),
                    page_subject(page),
                    format!(
                        "page '{}' is a second detail template for '{entity}' (after '{}')",
                        page.slug, first.slug
                    ),
                ));
            } else {
                seen.insert(entity, page);
            }
        }
    }
}

/// A block on a page kind that cannot render it.
#[derive(Debug)]
pub struct BlockPlacement;
impl Rule for BlockPlacement {
    fn id(&self) -> &'static str {
        "page/block-placement"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for page in &input.pages {
            // A card grid's template is rendered once per record, by the
            // detail renderer, whatever page the grid sits on: its blocks are
            // judged as a detail template's, not as the page's.
            let card_templates: Vec<String> = page
                .blocks
                .iter()
                .filter(|b| b.block_type == "card_grid")
                .map(|b| format!("{}/config/template/", b.path))
                .collect();
            for block in &page.blocks {
                let kind = if card_templates
                    .iter()
                    .any(|t| block.path.starts_with(t.as_str()))
                {
                    "detail_template"
                } else {
                    page.kind.as_str()
                };
                if renders_on(&block.block_type, kind) == Some(false) {
                    out.push(finding(
                        self,
                        block.path.clone(),
                        block_subject(block),
                        format!(
                            "block type '{}' does not render on a {} ('{}')",
                            block.block_type, kind, page.slug
                        ),
                    ));
                }
            }
        }
        // Inside a view, detail-placed sugar binds to the view's one entity
        // parameter; with none or several there is no record to bind to.
        for view in &input.views {
            if view.entity_params() == 1 {
                continue;
            }
            for block in &view.root {
                if placement(&block.block_type) == Some(Placement::Detail) {
                    out.push(finding(
                        self,
                        block.path.clone(),
                        block_subject(block),
                        format!(
                            "block type '{}' inside view '{}' needs exactly one entity parameter to bind to",
                            block.block_type, view.name
                        ),
                    ));
                }
            }
        }
    }
}

/// A block type no renderer knows.
#[derive(Debug)]
pub struct UnknownBlockType;
impl Rule for UnknownBlockType {
    fn id(&self) -> &'static str {
        "page/unknown-block-type"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        let blocks = input
            .pages
            .iter()
            .flat_map(|p| p.blocks.iter())
            .chain(input.contributions.iter().flat_map(|c| c.blocks.iter()));
        for block in blocks {
            if block.block_type.starts_with("custom:") {
                continue;
            }
            if placement(&block.block_type).is_none() {
                out.push(finding(
                    self,
                    block.path.clone(),
                    block_subject(block),
                    format!(
                        "block type '{}' is in neither renderer's vocabulary",
                        block.block_type
                    ),
                ));
            }
        }
    }
}

/// A page opening with the app's own name and tagline.
#[derive(Debug)]
pub struct TitleBlockInLayout;
impl Rule for TitleBlockInLayout {
    fn id(&self) -> &'static str {
        "page/title-block-in-layout"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        let Some(meta) = &input.meta else { return };
        for page in &input.pages {
            let mut top = page.blocks.iter().filter(|b| {
                // Top-level blocks only: their path has no `/config/` segment.
                !b.path.contains("/config/")
            });
            let (Some(first), Some(second)) = (top.next(), top.next()) else {
                continue;
            };
            let text = |b: &Block| {
                b.config
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .trim()
                    .to_owned()
            };
            if first.block_type == "heading"
                && second.block_type == "paragraph"
                && text(first) == meta.name.trim()
                && text(second) == meta.tagline.trim()
            {
                out.push(finding(
                    self,
                    first.path.clone(),
                    page_subject(page),
                    format!(
                        "page '{}' repeats the app's name and tagline as its title",
                        page.slug
                    ),
                ));
            }
        }
    }
}

/// A page with no blocks.
#[derive(Debug)]
pub struct EmptyPage;
impl Rule for EmptyPage {
    fn id(&self) -> &'static str {
        "page/empty-page"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for page in &input.pages {
            if page.kind != "custom" && page.blocks.is_empty() {
                out.push(finding(
                    self,
                    format!("{}/blocks", page.path()),
                    page_subject(page),
                    format!("page '{}' has no blocks", page.slug),
                ));
            }
        }
    }
}

/// The entity names a block renders.
fn block_entities(block: &Block) -> Vec<String> {
    [
        "entity_name",
        "schema_name",
        "related_entity_name",
        "entity",
    ]
    .iter()
    .filter_map(|k| block.config.get(*k).and_then(Value::as_str))
    .map(str::to_owned)
    .collect()
}

/// An entity no page renders.
#[derive(Debug)]
pub struct EntityWithoutPage;
impl Rule for EntityWithoutPage {
    fn id(&self) -> &'static str {
        "page/entity-without-page"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        if input.pages.is_empty() {
            // The materializer's default pages render every board.
            return;
        }
        let mut rendered: Vec<String> = Vec::new();
        for page in &input.pages {
            if let Some(e) = &page.entity_name {
                rendered.push(e.clone());
            }
            for block in &page.blocks {
                rendered.extend(block_entities(block));
            }
        }
        for board in &input.boards {
            if !rendered.iter().any(|r| r == &board.entity) {
                out.push(finding(
                    self,
                    board.path(),
                    Some(Subject::new("entity", board.entity.clone())),
                    format!("no page renders '{}'", board.entity),
                ));
            }
        }
        for entity in &input.entities {
            let has_board = input.boards.iter().any(|b| b.entity == entity.name);
            if !has_board && !rendered.iter().any(|r| r == &entity.name) {
                out.push(finding(
                    self,
                    format!("/entities/{}", entity.index),
                    Some(Subject::new("entity", entity.name.clone())),
                    format!("no page renders '{}'", entity.name),
                ));
            }
        }
    }
}

/// A job list with neither a schema id nor a schema name.
#[derive(Debug)]
pub struct JobListUnresolved;
impl Rule for JobListUnresolved {
    fn id(&self) -> &'static str {
        "page/job-list-unresolved"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for page in &input.pages {
            for block in &page.blocks {
                let applies = match block.block_type.as_str() {
                    "job_list" => true,
                    // On a detail page the entity's own board is implied.
                    "entity_job_list" => page.entity_name.is_none(),
                    _ => false,
                };
                if !applies {
                    continue;
                }
                let id = block
                    .config
                    .get("schema_id")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let name = block
                    .config
                    .get("schema_name")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if id.is_empty() && name.is_empty() {
                    out.push(finding(
                        self,
                        block.path.clone(),
                        block_subject(block),
                        format!("job list on page '{}' names no schema", page.slug),
                    ));
                }
            }
        }
    }
}

/// The entry of an `spa` page's directory, once a tool has inlined it:
/// `<dir>index.tsx`, which default-exports the page, must be among the
/// files. An empty `spa_files` is the compiler's output before inlining and
/// is the server's pre-flight check's to refuse, not this rule's.
#[derive(Debug)]
pub struct SpaEntry;
impl Rule for SpaEntry {
    fn id(&self) -> &'static str {
        "page/spa-entry"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for page in input.pages.iter().filter(|p| p.kind == "spa") {
            let Some(dir) = page.spa_dir.as_deref() else {
                continue;
            };
            if page.spa_files.is_empty() {
                continue;
            }
            let entry = format!("{dir}index.tsx");
            if !page.spa_files.iter().any(|f| f == &entry) {
                out.push(finding(
                    self,
                    page.path(),
                    page_subject(page),
                    format!(
                        "spa page '{}' has no `{entry}`; the entry default-exports the page",
                        page.slug
                    ),
                ));
            }
        }
    }
}

/// Only `.ts`/`.tsx` sources are bundled; anything else in
/// the directory is refused rather than silently dropped.
#[derive(Debug)]
pub struct SpaUnsupportedFile;
impl Rule for SpaUnsupportedFile {
    fn id(&self) -> &'static str {
        "page/spa-unsupported-file"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for page in input.pages.iter().filter(|p| p.kind == "spa") {
            for file in &page.spa_files {
                let inside = page.spa_dir.as_deref().is_some_and(|d| file.starts_with(d));
                let code = std::path::Path::new(file)
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("ts") || e.eq_ignore_ascii_case("tsx"));
                if !inside {
                    out.push(finding(
                        self,
                        page.path(),
                        page_subject(page),
                        format!(
                            "spa page '{}': `{file}` is outside its directory",
                            page.slug
                        ),
                    ));
                } else if !code {
                    out.push(finding(
                        self,
                        page.path(),
                        page_subject(page),
                        format!(
                            "spa page '{}': `{file}` is not bundled; only .ts and .tsx sources are (styles use the host's classes, assets are referenced by URL)",
                            page.slug
                        ),
                    ));
                }
            }
        }
    }
}

/// An `spa` page without a grant gets no SDK client — props and routing
/// only. Worth saying once, since most SPAs read something.
#[derive(Debug)]
pub struct SpaWithoutGrant;
impl Rule for SpaWithoutGrant {
    fn id(&self) -> &'static str {
        "page/spa-without-grant"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        for page in input
            .pages
            .iter()
            .filter(|p| p.kind == "spa" && p.grant.is_empty())
        {
            out.push(finding(
                self,
                page.path(),
                page_subject(page),
                format!(
                    "spa page '{}' declares no grant, so it gets no SDK client; add `using sdk read` if it reads records",
                    page.slug
                ),
            ));
        }
    }
}
