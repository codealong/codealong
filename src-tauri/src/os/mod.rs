//! Desktop/GUI OS modules (`apps`, `dialog`, `login`, `outline`, `windows`) plus re-exports of
//! every headless OS module from `codealong-sys` so callers keep writing `crate::os::*`.

pub use codealong_sys::os::*;

pub mod apps;
pub mod dialog;
pub mod login;
pub mod outline;
pub mod windows;

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    /// Every Rust source file in this crate and under `crates/*/src`, skipping any `os/` folder
    /// when `skip_os` is true, keyed by path relative to `src-tauri/`.
    fn sources(skip_os: bool) -> Vec<(String, String)> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut src_roots: Vec<PathBuf> = vec![root.join("src")];
        if let Ok(entries) = std::fs::read_dir(root.join("crates")) {
            let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
            dirs.sort();
            for dir in dirs {
                let src = dir.join("src");
                if src.is_dir() {
                    src_roots.push(src);
                }
            }
        }
        let mut out = Vec::new();
        for src in src_roots {
            let mut files = vec![src.clone()];
            while let Some(at) = files.pop() {
                if at.is_dir() {
                    if !skip_os || at != src.join("os") {
                        files.extend(std::fs::read_dir(&at).unwrap().flatten().map(|e| e.path()));
                    }
                    continue;
                }
                if at.extension().is_some_and(|e| e == "rs") {
                    out.push((at.strip_prefix(root).unwrap().display().to_string(), std::fs::read_to_string(&at).unwrap()));
                }
            }
        }
        out
    }

    /// Only the OS's own calls are picked as the engine is built, and only under `os/`: everything
    /// else compiles on every OS and goes by `current()`. A test of what only one OS has (its
    /// sounds, its `sips`) may say so by its `#[test]`.
    #[test]
    fn only_os_compiles_by_os() {
        let mut found = Vec::new();
        for (file, text) in sources(true) {
            let lines: Vec<&str> = text.lines().collect();
            for (i, line) in lines.iter().enumerate() {
                let under_test = i > 0 && lines[i - 1].trim() == "#[test]";
                if line.contains(&format!("target_{}", "os")) && !under_test {
                    found.push(format!("{file}:{}", i + 1));
                }
            }
        }
        assert!(found.is_empty(), "OS conditions outside os/: {found:?}");
    }

    /// std's canonicalize puts `\\?\` before every path on Windows, which Claude Code's, Codex's
    /// and Antigravity's settings and git don't take for the same folder; dunce's leaves it off.
    #[test]
    fn paths_are_made_real_by_dunce() {
        let std_ones = [format!("fs::{}(", "canonicalize"), format!(".{}()", "canonicalize")];
        let found: Vec<String> = sources(false)
            .into_iter()
            .flat_map(|(file, text)| {
                let lines: Vec<String> = text.lines().enumerate().filter(|(_, l)| std_ones.iter().any(|s| l.contains(s.as_str()))).map(|(i, _)| format!("{file}:{}", i + 1)).collect();
                lines
            })
            .collect();
        assert!(found.is_empty(), "std's canonicalize, not dunce's: {found:?}");
    }

    #[test]
    fn in_tests_is_true_across_crates() {
        assert!(in_tests());
    }

    #[test]
    fn sys_app_version_matches_package_version() {
        assert_eq!(codealong_sys::APP_VERSION, env!("CARGO_PKG_VERSION"));
        assert_eq!(codealong_engine::APP_VERSION, env!("CARGO_PKG_VERSION"));
    }

    #[test]
    fn internal_crates_never_report_their_own_pkg_version() {
        let mut found = Vec::new();
        for (file, text) in sources(false) {
            if !file.starts_with("crates/") {
                continue;
            }
            for (i, line) in text.lines().enumerate() {
                if line.contains("CARGO_PKG_VERSION") {
                    found.push(format!("{file}:{}", i + 1));
                }
            }
        }
        assert!(found.is_empty(), "internal crates must use codealong-sys's APP_VERSION (tauri.conf.json's), not CARGO_PKG_VERSION: {found:?}");
    }
}
