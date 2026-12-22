// SPDX-FileCopyrightText: 2026 FastYoke, Inc.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Sets `cfg(fastyoke_monorepo)` when the crate sits in the FastYoke
//! monorepo, next to the language corpus, the language site, the Studio
//! fixtures and the shipped apps that some tests read. Outside it (the
//! published crate, the public repository) those tests are compiled out
//! and every other test runs.

use std::path::Path;

fn main() {
    println!("cargo::rustc-check-cfg=cfg(fastyoke_monorepo)");
    println!("cargo::rerun-if-changed=build.rs");
    let Ok(dir) = std::env::var("CARGO_MANIFEST_DIR") else {
        return;
    };
    let dir = Path::new(&dir);
    let monorepo = dir.join("../fastyoke-lang/corpus").is_dir()
        && dir.join("../../web/content-lang").is_dir()
        && dir.join("../../packages/lang").is_dir()
        && dir.join("../../frontend/src").is_dir()
        && dir.join("../../backend/assets/yokes").is_dir();
    if monorepo {
        println!("cargo::rustc-cfg=fastyoke_monorepo");
    }
}
