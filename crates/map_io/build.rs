//! Records the commit the program is built from (`ATLAS_BUILD_COMMIT`), so
//! two builds with the same version number can be told apart. Without git
//! (a source archive), nothing is recorded.
use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("../..");
    let git = root.join(".git");
    // rebuilt when the checked-out commit changes, not on every edit
    for watched in [git.join("HEAD"), git.join("packed-refs")] {
        if watched.exists() {
            println!("cargo:rerun-if-changed={}", watched.display());
        }
    }
    if let Some(branch) = fs::read_to_string(git.join("HEAD")).ok().and_then(|head| head.strip_prefix("ref: ").map(|r| r.trim().to_owned())) {
        let file = git.join(branch);
        if file.exists() {
            println!("cargo:rerun-if-changed={}", file.display());
        }
    }
    let commit = Command::new("git")
        .args(["rev-parse", "--short=9", "HEAD"])
        .current_dir(&root)
        .output()
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_hexdigit()));
    if let Some(commit) = commit {
        println!("cargo:rustc-env=ATLAS_BUILD_COMMIT={commit}");
    }
}
