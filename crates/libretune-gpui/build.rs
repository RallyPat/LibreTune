//! Stamps the version and the build id the status bar and About show, and
//! puts the icon in the Windows .exe.
//!
//! The version is `LIBRETUNE_VERSION` when set (`scripts/package.sh`: the
//! release's tag, a nightly's date), else the workspace's. The build id is
//! the commit's date and short hash (`2026.12.11+g0042ec2`), from the commit
//! rather than the clock, so a commit always gets the same id. Outside a git
//! checkout it is "unknown".

use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (out.status.success() && !text.is_empty()).then_some(text)
}

fn main() {
    // Rebuild the id when HEAD moves (worktrees keep HEAD apart from refs).
    for path in ["HEAD", "refs/heads"] {
        if let Some(p) = git(&["rev-parse", "--git-path", path]) {
            println!("cargo:rerun-if-changed={p}");
        }
    }
    let build_id = match (
        git(&["log", "-1", "--format=%cd", "--date=format:%Y.%m.%d"]),
        git(&["rev-parse", "--short", "HEAD"]),
    ) {
        (Some(date), Some(sha)) => format!("{date}+g{sha}"),
        _ => "unknown".to_string(),
    };
    println!("cargo:rustc-env=LIBRETUNE_BUILD_ID={build_id}");

    println!("cargo:rerun-if-env-changed=LIBRETUNE_VERSION");
    let version = std::env::var("LIBRETUNE_VERSION")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string());
    println!("cargo:rustc-env=LIBRETUNE_VERSION={version}");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=app-icon");
        embed_resource::compile("app-icon/windows.rc", embed_resource::NONE)
            .manifest_optional()
            .expect("compile the .exe's icon");
    }
}
