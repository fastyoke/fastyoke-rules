// SPDX-FileCopyrightText: 2026 FastYoke, Inc.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! `meta/*` — document metadata: the Yoke spec version, the slug, and
//! whether an `engine` manifest may appear. Validating the manifest's
//! contents needs the FastYoke server's validator, so that rule is
//! implemented in the server (see [`crate::catalog::Home::Hub`]).

use super::{finding, Rule};
use crate::input::RuleInput;
use crate::report::{Finding, Subject};

/// The spec major this ruleset supports.
pub const SUPPORTED_SPEC_MAJOR: u32 = 1;

// The finding constructor takes an `Option<Subject>`.
/// The finding subject for document-level findings: the app itself.
#[allow(clippy::unnecessary_wraps)]
fn app_subject() -> Option<Subject> {
    Some(Subject::new("app", "app"))
}

/// A spec major newer than the ruleset's.
#[derive(Debug)]
pub struct SpecVersionUnsupported;
impl Rule for SpecVersionUnsupported {
    fn id(&self) -> &'static str {
        "meta/spec-version-unsupported"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        let Some(meta) = &input.meta else { return };
        let major = meta
            .spec_version
            .split('.')
            .next()
            .and_then(|m| m.parse::<u32>().ok());
        match major {
            Some(m) if m <= SUPPORTED_SPEC_MAJOR => {}
            _ => out.push(finding(
                self,
                "/meta/spec_version",
                app_subject(),
                format!(
                    "spec_version '{}' is newer than the supported major {SUPPORTED_SPEC_MAJOR}",
                    meta.spec_version
                ),
            )),
        }
    }
}

/// An engine manifest under the tenant profile.
#[derive(Debug)]
pub struct EngineInTenantMode;
impl Rule for EngineInTenantMode {
    fn id(&self) -> &'static str {
        "meta/engine-in-tenant-mode"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        if input.meta.as_ref().is_some_and(|m| m.engine) {
            out.push(finding(
                self,
                "/engine",
                app_subject(),
                "an engine manifest requires internal mode (the super-admin export)",
            ));
        }
    }
}

/// Whether `s` is bare kebab-case: non-empty ASCII lowercase letters,
/// digits and single hyphens, with no leading or trailing hyphen. A dot (as
/// in a `fastyoke.` prefix) or an uppercase letter fails.
fn is_bare_kebab(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('-')
        && !s.ends_with('-')
        && !s.contains("--")
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// A slug that is not bare kebab-case.
#[derive(Debug)]
pub struct SlugShape;
impl Rule for SlugShape {
    fn id(&self) -> &'static str {
        "meta/slug-shape"
    }
    fn check(&self, input: &RuleInput, out: &mut Vec<Finding>) {
        let Some(meta) = &input.meta else { return };
        if let Some(bare) = meta.slug.strip_prefix("fastyoke.") {
            let mut f = finding(
                self,
                "/meta/slug",
                app_subject(),
                format!(
                    "slug '{}' carries the catalogue prefix; write it bare",
                    meta.slug
                ),
            );
            // In Yoke source a bare `app name` compiles to the first-party
            // id; the backticked name is the slug verbatim.
            f.fix = Some(format!(
                "write the slug as `{bare}` (in Yoke source: app `{bare}` \"…\"); \
                 the catalogue id fastyoke.{bare} is derived from it"
            ));
            out.push(f);
        } else if !is_bare_kebab(&meta.slug) {
            let mut f = finding(
                self,
                "/meta/slug",
                app_subject(),
                format!("slug '{}' is not kebab-case", meta.slug),
            );
            f.fix = Some(
                "write the slug in kebab-case: lowercase letters, digits and single hyphens \
                 (`bike-shop`)"
                    .to_owned(),
            );
            out.push(f);
        }
    }
}
