// SPDX-FileCopyrightText: 2026 FastYoke, Inc.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Public error pages for the language site.
//!
//! [`generate`] returns one markdown document per catalogue id, plus
//! `error/index.md`. Paths are relative to the language site's content
//! root, where an `error/<id>` route serves each page. The page
//! states the rule's default severity, the ruleset version that introduced
//! it, what it checks, how to fix it, and a link to the public page in `doc_ref`.
//!
//! The ignored test `regenerate_error_pages` rewrites the committed tree.
//! `error_pages_match_catalog` fails when that tree drifts.

use std::fmt::Write as _;

use crate::catalog::{RuleMeta, CATALOG, RULESET_VERSION};

/// Where the index page goes, relative to the site's content root.
const INDEX_PATH: &str = "error/index.md";
/// The index page's title, used in its front matter and its `#` heading.
const INDEX_TITLE: &str = "Errors";
/// The index page's front-matter summary.
const INDEX_SUMMARY: &str = "Ruleset diagnostics, grouped by family.";

/// Render the public ruleset error index.
///
/// Each item is `(relative path, markdown)`. There is one
/// `error/<family>/<name>.md` per [`CATALOG`] id (`family/name`), plus
/// `error/index.md` listing those ids by family.
#[must_use]
pub fn generate() -> Vec<(String, String)> {
    let mut pages = Vec::with_capacity(CATALOG.len() + 1);
    pages.push((INDEX_PATH.to_owned(), index_page()));
    for meta in CATALOG {
        pages.push((rule_path(meta.id), rule_page(meta)));
    }
    pages
}

/// The public page for a catalogue id, the same markdown [`generate`] writes
/// for that id. The index is not a code.
#[must_use]
pub fn explain(id: &str) -> Option<String> {
    CATALOG.iter().find(|meta| meta.id == id).map(rule_page)
}

/// One keyword-index row per catalogue id: the id, and `/error/<id>`.
#[must_use]
pub fn keywords() -> Vec<(String, String)> {
    CATALOG
        .iter()
        .map(|meta| {
            let id = meta.id;
            (id.to_owned(), format!("/error/{id}"))
        })
        .collect()
}

/// The provenance line every generated page carries, naming the
/// [`RULESET_VERSION`] it was generated from so a stale page is visible.
fn banner() -> String {
    format!("Generated from the language definition for ruleset {RULESET_VERSION}.")
}

/// `error/<family>/<name>.md` from an id `family/name`; an id with no `/`
/// becomes `error/<id>.md`.
fn rule_path(id: &str) -> String {
    match id.split_once('/') {
        Some((family, name)) => format!("error/{family}/{name}.md"),
        None => format!("error/{id}.md"),
    }
}

/// The index page: front matter, heading, banner, a pointer to the
/// compiler's own index, then one `## family` section per family listing
/// each id with its summary. Families appear in the order of their first
/// rule in [`CATALOG`], and a family's rules are gathered under its one
/// heading even when the catalog interleaves them.
fn index_page() -> String {
    index_page_of(CATALOG)
}

/// [`index_page`] over `catalog`.
fn index_page_of(catalog: &[RuleMeta]) -> String {
    let mut out = String::new();
    push_frontmatter(&mut out, INDEX_TITLE, INDEX_SUMMARY);
    write_block(&mut out, &format!("# {INDEX_TITLE}"));
    write_block(&mut out, &banner());
    write_block(
        &mut out,
        "Compiler diagnostics are listed on [the compiler index](/error/compiler).",
    );
    let mut families: Vec<&str> = Vec::new();
    for meta in catalog {
        if !families.contains(&meta.family) {
            families.push(meta.family);
        }
    }
    for (i, family) in families.iter().enumerate() {
        if i > 0 {
            let _ = writeln!(out);
        }
        let _ = writeln!(out, "## {family}");
        let _ = writeln!(out);
        for meta in catalog.iter().filter(|meta| meta.family == *family) {
            let id = meta.id;
            let summary = meta.summary;
            let _ = writeln!(out, "- [`{id}`](/error/{id}) — {summary}");
        }
    }
    out
}

/// One rule's page: front matter, heading, banner, then severity, the
/// ruleset version it appeared in, summary and fix, and a "See also" link
/// when the rule has a [`RuleMeta::doc_ref`].
fn rule_page(meta: &RuleMeta) -> String {
    let mut out = String::new();
    push_frontmatter(&mut out, meta.id, meta.summary);
    let id = meta.id;
    write_block(&mut out, &format!("# {id}"));
    write_block(&mut out, &banner());
    let severity = meta.default_severity.as_str();
    write_block(&mut out, &format!("**Severity:** {severity}"));
    let since = meta.since;
    write_block(&mut out, &format!("**Since:** {since}"));
    let summary = meta.summary;
    write_block(&mut out, &format!("**Summary:** {summary}"));
    let fix = meta.fix;
    write_block(&mut out, &format!("**Fix:** {fix}"));
    if !meta.doc_ref.is_empty() {
        let href = meta.doc_ref;
        let _ = writeln!(out, "**See also:** [{href}]({href})");
    }
    out
}

/// Append YAML front matter (`title`, `summary`, `layout: language`) and a
/// blank line to `out`. Both values are quoted with [`yaml_double`].
fn push_frontmatter(out: &mut String, title: &str, summary: &str) {
    let title = yaml_double(title);
    let summary = yaml_double(summary);
    let _ = writeln!(out, "---");
    let _ = writeln!(out, "title: {title}");
    let _ = writeln!(out, "summary: {summary}");
    let _ = writeln!(out, "layout: language");
    let _ = writeln!(out, "---");
    let _ = writeln!(out);
}

/// Append `text` as one markdown paragraph: the text, then a blank line.
/// Writing to a `String` cannot fail, so the `fmt::Result` is discarded.
fn write_block(out: &mut String, text: &str) {
    let _ = writeln!(out, "{text}");
    let _ = writeln!(out);
}

/// A double-quoted YAML scalar. Summaries contain `:`, so they cannot be bare.
fn yaml_double(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '\\' | '"' => {
                out.push('\\');
                out.push(c);
            }
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]
    // Most of these serve the page checks that need the monorepo's site.
    #![cfg_attr(not(fastyoke_monorepo), allow(unused_imports))]

    use std::collections::{BTreeMap, BTreeSet};
    use std::fs;
    use std::path::{Path, PathBuf};

    use super::{
        explain, generate, index_page_of, rule_path, yaml_double, RuleMeta, CATALOG, INDEX_PATH,
        RULESET_VERSION,
    };
    use crate::catalog::Home;
    use crate::Severity;

    #[cfg(fastyoke_monorepo)]
    /// The command that rewrites the site's committed `error/` pages. It is
    /// printed on drift and is not part of any page.
    const REGENERATE: &str =
        "cargo test -p fastyoke-rules --lib pages::tests::regenerate_error_pages -- --ignored";

    #[cfg(fastyoke_monorepo)]
    const FORBIDDEN: &[&str] = &["CLAUDE.md", "docs/superpowers", "crates/"];

    #[test]
    fn the_index_has_one_section_per_family() {
        let meta = |id: &'static str, family: &'static str| RuleMeta {
            id,
            family,
            default_severity: Severity::Warning,
            since: "1.0",
            doc_ref: "",
            summary: "s",
            fix: "f",
            home: Home::Crate,
        };
        let page = index_page_of(&[
            meta("fsm/a", "fsm"),
            meta("page/b", "page"),
            meta("fsm/c", "fsm"),
        ]);
        assert_eq!(page.matches("## fsm").count(), 1, "{page}");
        assert_eq!(page.matches("## page").count(), 1, "{page}");
        let fsm_c = page.find("fsm/c").unwrap();
        assert!(fsm_c < page.find("## page").unwrap(), "{page}");
    }

    #[cfg(fastyoke_monorepo)]
    #[test]
    fn error_pages_match_catalog() {
        let pages = generate();
        assert_bijection(&pages);
        assert_index(
            pages
                .iter()
                .find(|(path, _)| path == INDEX_PATH)
                .map(|(_, md)| md.as_str()),
        );
        assert_matches_disk(&pages);
    }

    #[cfg(fastyoke_monorepo)]
    #[test]
    #[ignore = "writes web/content-lang/error; run on demand only"]
    fn regenerate_error_pages() {
        let root = content_root();
        let pages = generate();
        let mut keep = BTreeSet::new();
        for (rel, md) in &pages {
            let path = root.join(rel);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)
                    .unwrap_or_else(|err| panic!("mkdir {}: {err}", parent.display()));
            }
            fs::write(&path, md).unwrap_or_else(|err| panic!("write {rel}: {err}"));
            keep.insert(rel.clone());
            eprintln!("wrote {rel}");
        }
        let error_dir = root.join("error");
        let mut committed = BTreeSet::new();
        if error_dir.exists() {
            walk(&error_dir, "error", &mut committed)
                .unwrap_or_else(|err| panic!("read {}: {err}", error_dir.display()));
        }
        for rel in committed.difference(&keep) {
            let path = root.join(rel);
            fs::remove_file(&path).unwrap_or_else(|err| panic!("remove {rel}: {err}"));
            eprintln!("removed {rel}");
        }
    }

    #[cfg(fastyoke_monorepo)]
    fn assert_bijection(pages: &[(String, String)]) {
        let mut by_path: BTreeMap<&str, &str> = BTreeMap::new();
        for (path, md) in pages {
            assert!(
                by_path.insert(path.as_str(), md.as_str()).is_none(),
                "duplicate path {path}"
            );
            assert_public(path, md);
        }
        assert!(by_path.contains_key(INDEX_PATH), "missing {INDEX_PATH}");

        let mut from_catalog = BTreeSet::new();
        for meta in CATALOG {
            let (family, name) = meta
                .id
                .split_once('/')
                .unwrap_or_else(|| panic!("{}: id has no family", meta.id));
            assert_eq!(family, meta.family, "{}", meta.id);
            assert!(!name.is_empty(), "{}: empty name", meta.id);
            assert!(!name.contains('/'), "{}: extra slash", meta.id);
            let path = format!("error/{family}/{name}.md");
            assert_eq!(path, rule_path(meta.id));
            let md = by_path
                .get(path.as_str())
                .unwrap_or_else(|| panic!("no page for {}", meta.id));
            assert_rule_page(meta, md);
            assert!(from_catalog.insert(path), "{}: duplicate id", meta.id);
        }

        let mut from_pages = BTreeSet::new();
        for path in by_path.keys() {
            if *path == INDEX_PATH {
                continue;
            }
            let id = path
                .strip_prefix("error/")
                .and_then(|rest| rest.strip_suffix(".md"))
                .unwrap_or_else(|| panic!("{path}: not error/<family>/<name>.md"));
            assert!(
                CATALOG.iter().any(|meta| meta.id == id),
                "{path} is not a catalogue id"
            );
            from_pages.insert((*path).to_owned());
        }
        assert_eq!(from_pages, from_catalog);
        assert_eq!(pages.len(), CATALOG.len() + 1);
    }

    #[test]
    fn explain_includes_the_rule_summary() {
        let meta = CATALOG
            .iter()
            .find(|meta| meta.id == "fsm/unknown-state")
            .unwrap_or_else(|| panic!("fsm/unknown-state"));
        let md = explain("fsm/unknown-state").unwrap_or_else(|| panic!("page"));
        assert!(md.contains(meta.summary), "{}", meta.summary);
        assert!(md.contains(&format!("# {}", meta.id)));
        let generated = generate()
            .into_iter()
            .find(|(path, _)| path == "error/fsm/unknown-state.md")
            .map_or_else(|| panic!("generated page"), |(_, page)| page);
        assert_eq!(md, generated);
        assert!(explain("syntax/closed-grammar").is_none());
    }

    #[test]
    fn keyword_rows_are_error_paths() {
        let rows = super::keywords();
        assert_eq!(rows.len(), CATALOG.len());
        for meta in CATALOG {
            assert!(
                rows.iter()
                    .any(|(term, path)| term == meta.id && path == &format!("/error/{}", meta.id)),
                "{}",
                meta.id
            );
        }
    }

    #[cfg(fastyoke_monorepo)]
    fn assert_rule_page(meta: &crate::catalog::RuleMeta, md: &str) {
        assert!(
            md.contains(&format!("\ntitle: {}\n", yaml_double(meta.id))),
            "{}: frontmatter title",
            meta.id
        );
        assert!(
            md.contains(&format!("\nsummary: {}\n", yaml_double(meta.summary))),
            "{}: frontmatter summary",
            meta.id
        );
        assert!(md.contains("\nlayout: language\n"), "{}: layout", meta.id);

        let lines = meaningful_lines(md);
        let banner = expected_banner();
        let severity = format!("**Severity:** {}", meta.default_severity.as_str());
        let since = format!("**Since:** {}", meta.since);
        let summary = format!("**Summary:** {}", meta.summary);
        let fix = format!("**Fix:** {}", meta.fix);
        let h1 = format!("# {}", meta.id);
        let mut lines = lines.into_iter();
        assert_eq!(lines.next().as_deref(), Some(h1.as_str()), "{}", meta.id);
        assert_eq!(
            lines.next().as_deref(),
            Some(banner.as_str()),
            "{}",
            meta.id
        );
        assert_eq!(
            lines.next().as_deref(),
            Some(severity.as_str()),
            "{}",
            meta.id
        );
        assert_eq!(lines.next().as_deref(), Some(since.as_str()), "{}", meta.id);
        assert_eq!(
            lines.next().as_deref(),
            Some(summary.as_str()),
            "{}",
            meta.id
        );
        assert_eq!(lines.next().as_deref(), Some(fix.as_str()), "{}", meta.id);
        if meta.doc_ref.is_empty() {
            assert!(lines.next().is_none(), "{}: unexpected extra body", meta.id);
        } else {
            let see_also = format!("**See also:** [{}]({})", meta.doc_ref, meta.doc_ref);
            assert_eq!(
                lines.next().as_deref(),
                Some(see_also.as_str()),
                "{}",
                meta.id
            );
            assert!(lines.next().is_none(), "{}: unexpected extra body", meta.id);
        }
    }

    #[cfg(fastyoke_monorepo)]
    fn assert_index(md: Option<&str>) {
        let md = md.unwrap_or_else(|| panic!("missing {INDEX_PATH}"));
        assert_public(INDEX_PATH, md);
        for meta in CATALOG {
            assert!(!md.contains(meta.doc_ref), "index renders {}", meta.doc_ref);
        }
        assert!(md.contains(&format!("\ntitle: {}\n", yaml_double("Errors"))));
        assert!(md.contains(&format!(
            "\nsummary: {}\n",
            yaml_double("Ruleset diagnostics, grouped by family.")
        )));
        assert!(md.contains("\nlayout: language\n"));

        let lines = meaningful_lines(md);
        let banner = expected_banner();
        assert_eq!(lines.first().map(String::as_str), Some("# Errors"));
        assert_eq!(lines.get(1).map(String::as_str), Some(banner.as_str()));
        let pointer = "Compiler diagnostics are listed on [the compiler index](/error/compiler).";
        let pointer_at = md
            .find(pointer)
            .unwrap_or_else(|| panic!("index missing the compiler index link"));
        let banner_at = md.find(&banner).unwrap_or_else(|| panic!("missing banner"));
        assert!(pointer_at > banner_at, "compiler link follows the banner");
        let first_family = md
            .find("\n## ")
            .unwrap_or_else(|| panic!("missing families"));
        assert!(
            pointer_at < first_family,
            "compiler link precedes the families"
        );

        let families: BTreeSet<&str> = CATALOG.iter().map(|meta| meta.family).collect();
        let headings = lines.iter().filter(|line| line.starts_with("## ")).count();
        assert_eq!(headings, families.len(), "index family headings");

        let mut cursor = 0;
        let mut current = "";
        for meta in CATALOG {
            if meta.family != current {
                let marker = format!("\n## {}\n\n", meta.family);
                let pos = md
                    .find(&marker)
                    .unwrap_or_else(|| panic!("missing family heading {}", meta.family));
                assert!(pos > cursor, "family {} out of order", meta.family);
                cursor = pos;
                current = meta.family;
            }
            let item = format!("- [`{}`](/error/{}) — {}", meta.id, meta.id, meta.summary);
            let pos = md
                .find(&item)
                .unwrap_or_else(|| panic!("index missing {}", meta.id));
            assert!(pos > cursor, "{} listed outside its family", meta.id);
            cursor = pos;
        }
    }

    #[cfg(fastyoke_monorepo)]
    fn assert_matches_disk(pages: &[(String, String)]) {
        let root = content_root();
        let mut expected = BTreeSet::new();
        for (rel, md) in pages {
            let path = root.join(rel);
            let disk = fs::read_to_string(&path).unwrap_or_else(|err| {
                panic!("{rel} is missing ({err}); regenerate with: {REGENERATE}");
            });
            assert_eq!(disk, *md, "{rel} is stale; regenerate with: {REGENERATE}");
            expected.insert(rel.clone());
        }
        let error_dir = root.join("error");
        let mut committed = BTreeSet::new();
        walk(&error_dir, "error", &mut committed)
            .unwrap_or_else(|err| panic!("read {}: {err}", error_dir.display()));
        let extra: Vec<_> = committed.difference(&expected).cloned().collect();
        let missing: Vec<_> = expected.difference(&committed).cloned().collect();
        assert!(
            extra.is_empty() && missing.is_empty(),
            "error tree drifted; extra {extra:?}; missing {missing:?}; regenerate with: {REGENERATE}"
        );
    }

    #[cfg(fastyoke_monorepo)]
    fn assert_public(path: &str, md: &str) {
        for needle in FORBIDDEN {
            assert!(!md.contains(needle), "{path} contains {needle}");
        }
    }

    #[cfg(fastyoke_monorepo)]
    fn expected_banner() -> String {
        format!("Generated from the language definition for ruleset {RULESET_VERSION}.")
    }

    #[cfg(fastyoke_monorepo)]
    fn meaningful_lines(md: &str) -> Vec<String> {
        let body = md
            .split_once("---\n")
            .and_then(|(_, rest)| rest.split_once("---\n"))
            .map_or(md, |(_, body)| body);
        body.lines()
            .map(str::trim_end)
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect()
    }

    #[cfg(fastyoke_monorepo)]
    fn content_root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../web/content-lang")
    }

    #[cfg(fastyoke_monorepo)]
    /// Ruleset pages only. `error/syntax/` and `error/compile/` belong to the
    /// language crate's diagnostic catalog and are not this generator's output.
    /// [`COMPILER_OWNED`] are language pages that sit in a shared family directory.
    const COMPILER_OWNED: &[&str] = &[
        "error/page/dashboard-body.md",
        "error/page/spa-body.md",
        "error/page/spa-dir-shape.md",
        "error/page/spa-in-detail-nav.md",
        "error/view/arg-type.md",
        "error/view/each-over-record-local.md",
        "error/view/ref-traversal-in-browser.md",
        "error/view/unbound-name.md",
        "error/workflow/unknown-alias.md",
    ];

    #[cfg(fastyoke_monorepo)]
    fn walk(dir: &Path, rel: &str, out: &mut BTreeSet<String>) -> std::io::Result<()> {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let path = entry.path();
            if path.is_dir() {
                if name == "syntax" || name == "compile" {
                    continue;
                }
                let child = format!("{rel}/{name}");
                walk(&path, &child, out)?;
            } else if name.ends_with(".md") {
                // `error/compiler.md` is the language crate's index. This
                // generator does not own it.
                if rel == "error" && name == "compiler.md" {
                    continue;
                }
                // Compiler diagnostics that share a ruleset family directory.
                // Skipping them keeps `regenerate_error_pages` from deleting
                // the language crate's pages.
                let child = format!("{rel}/{name}");
                if COMPILER_OWNED.contains(&child.as_str()) {
                    continue;
                }
                out.insert(child);
            }
        }
        Ok(())
    }
}
