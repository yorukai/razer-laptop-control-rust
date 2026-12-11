//! Build script shared by the app, CLI and daemon. It embeds the version as
//! `BLADECONTROL_VERSION`: the plain version for releases (`BLADECONTROL_RELEASE=1`) and builds
//! without git, otherwise the version with the commit, e.g. `1.2.0+git.09e4bbf`.

use std::env;
use std::path::Path;
use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    let output = Command::new("git").args(args).output().ok()?;
    let text = String::from_utf8(output.stdout).ok()?.trim().to_string();
    (output.status.success() && !text.is_empty()).then_some(text)
}

fn main() {
    println!("cargo:rerun-if-env-changed=BLADECONTROL_RELEASE");
    let version = env::var("CARGO_PKG_VERSION").expect("cargo sets CARGO_PKG_VERSION");
    let release = env::var("BLADECONTROL_RELEASE").is_ok_and(|v| !v.is_empty() && v != "0");

    let commit = if release {
        None
    } else {
        git(&["rev-parse", "--short=7", "HEAD"])
    };
    if commit.is_some() {
        // Rebuild when HEAD moves to another commit.
        if let Some(dir) = git(&["rev-parse", "--absolute-git-dir"]) {
            let dir = Path::new(&dir);
            let mut watched = vec![dir.join("HEAD"), dir.join("packed-refs")];
            if let Some(branch) = git(&["symbolic-ref", "-q", "HEAD"]) {
                watched.push(dir.join(branch));
            }
            for path in watched.iter().filter(|path| path.exists()) {
                println!("cargo:rerun-if-changed={}", path.display());
            }
        }
    }

    let full = match commit {
        Some(commit) => format!("{version}+git.{commit}"),
        None => version,
    };
    println!("cargo:rustc-env=BLADECONTROL_VERSION={full}");
}
