//! No code: Cargo.toml says what this crate is for. The tests hold its lines to what cargo would
//! build, by asking cargo (`cargo tree`, which builds nothing).

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::process::Command;

    /// The crates that carry this one, each of which a session builds by itself.
    const PARTS: [&str; 5] = ["codealong-model", "codealong-core", "codealong-github", "codealong-terminals", "codealong-engine"];
    /// Everything a build takes, and then only what's built for the target: a crate can be built
    /// for the target and for the machine doing the build with different features, and the first
    /// listing alone would take one side's copy for the other's.
    const EDGES: [&str; 2] = ["normal,build,dev", "no-build,no-proc-macro"];
    /// A target for each OS the app is built for. Cargo works features out for the target it's
    /// asked for, and only a Windows build reads the lines under `[target.'cfg(windows)']`: asked
    /// for the Mac's alone, the tests let the Linux and Windows lines go stale, as a dependency's
    /// update did to `windows-sys` 0.101's. `cargo tree` answers for a target whose toolchain
    /// isn't installed, here and on CI's runners.
    const TARGETS: [&str; 3] = ["aarch64-apple-darwin", "x86_64-unknown-linux-gnu", "x86_64-pc-windows-msvc"];

    fn tree(args: &[&str]) -> String {
        // Read at run time: the test's binary is shared between checkouts (docs/development.md).
        let dir = std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo runs a test with CARGO_MANIFEST_DIR set");
        let out = Command::new(env!("CARGO")).current_dir(dir).args(["tree", "--locked"]).args(args).output().expect("run cargo tree");
        assert!(out.status.success(), "cargo tree {args:?} failed: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).expect("cargo tree prints UTF-8")
    }

    /// Other people's crates as cargo would build them for `package` (for the whole workspace when
    /// there is none) on `target`, a line each: its name, its version and its features.
    fn built(package: Option<&str>, target: &str, edges: &str) -> BTreeSet<String> {
        let mut args = vec!["--target", target, "--prefix", "none", "--format", "{p} [{f}]", "--edges", edges];
        match package {
            Some(package) => args.extend(["--package", package]),
            None => args.push("--workspace"),
        }
        theirs(&tree(&args))
    }

    /// The lines of `cargo tree` that are other people's crates, without its mark for one listed before.
    fn theirs(listing: &str) -> BTreeSet<String> {
        listing.lines().map(|line| line.trim_end_matches(" (*)")).filter(|line| !line.is_empty() && !line.starts_with("codealong")).map(str::to_string).collect()
    }

    /// What `part` builds that the whole workspace doesn't, each with what the whole builds of that crate.
    fn apart(part: &BTreeSet<String>, whole: &BTreeSet<String>) -> Vec<String> {
        let name = |line: &str| line.split(' ').next().unwrap_or(line).to_string();
        part.difference(whole)
            .map(|line| {
                let whole: Vec<&str> = whole.iter().filter(|w| name(w) == name(line)).map(String::as_str).collect();
                format!("`{line}`, where the whole workspace builds {}", if whole.is_empty() { "none".to_string() } else { format!("`{}`", whole.join("` and `")) })
            })
            .collect()
    }

    /// The crates of a `cargo tree --prefix depth --format '|{p}'` listing that only `user` depends on.
    fn used_only_by(listing: &str, user: &str) -> Vec<String> {
        let name = |text: &str| text.split(' ').take(2).collect::<Vec<_>>().join(" ");
        let mut above: Vec<String> = Vec::new();
        let mut users: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for line in listing.lines() {
            let Some((depth, text)) = line.split_once('|') else { continue };
            let Ok(depth) = depth.parse::<usize>() else { continue };
            above.truncate(depth);
            if let Some(parent) = above.last() {
                users.entry(name(text)).or_default().insert(parent.clone());
            }
            above.push(name(text));
        }
        users.into_iter().filter(|(_, by)| by.iter().all(|u| u.split(' ').next() == Some(user))).map(|(name, _)| name).collect()
    }

    #[test]
    fn a_part_of_the_workspace_builds_its_dependencies_as_the_whole_does() {
        let mut found = Vec::new();
        for target in TARGETS {
            for edges in EDGES {
                let whole = built(None, target, edges);
                assert!(whole.len() > 100, "cargo tree listed {} crates for the workspace on {target}", whole.len());
                for part in PARTS {
                    found.extend(apart(&built(Some(part), target, edges), &whole).into_iter().map(|line| format!("{part} by itself on {target} builds {line}")));
                }
            }
        }
        found.sort();
        found.dedup();
        assert!(
            found.is_empty(),
            "Cargo would compile these crates once for a part of the workspace and again for the whole of it. \
             Give each the features it lacks in crates/unify/Cargo.toml, whose header says where a line goes:\n{}",
            found.join("\n")
        );
    }

    #[test]
    fn no_line_keeps_a_crate_that_nothing_else_depends_on() {
        let listing = tree(&["--workspace", "--prefix", "depth", "--format", "|{p}", "--edges", "normal,build,dev"]);
        assert!(listing.lines().any(|line| line.starts_with("1|")), "cargo tree listed no dependencies");
        let alone = used_only_by(&listing, "codealong-unify");
        assert!(alone.is_empty(), "Only crates/unify/Cargo.toml still depends on these, so they're built for nothing. Take their lines out: {alone:?}");
    }

    #[test]
    fn a_crate_built_with_fewer_features_for_a_part_is_found() {
        let whole = theirs("serde v1.0.230 [alloc,default,rc]\ncodealong-sys v0.1.0 (/a/crates/sys) [in-tests]\nsyn v2.0.1 (proc-macro) []\nbase64 v0.21.7 [std]\nbase64 v0.23.1 [alloc,std] (*)\n");
        assert_eq!(whole.len(), 4, "the workspace's own crates aren't other people's, and a crate listed twice is one: {whole:?}");
        let part = theirs("serde v1.0.230 [alloc,default]\nsyn v2.0.1 (proc-macro) [] (*)\nbase64 v0.23.1 [alloc,std]\nurl v2.5.0 []\n");
        assert_eq!(
            apart(&part, &whole),
            ["`serde v1.0.230 [alloc,default]`, where the whole workspace builds `serde v1.0.230 [alloc,default,rc]`", "`url v2.5.0 []`, where the whole workspace builds none"]
        );
        assert!(apart(&whole, &whole).is_empty());
    }

    #[test]
    fn a_crate_only_this_one_depends_on_is_found() {
        let listing = "0|codealong-unify v0.1.0 (/a/crates/unify)\n1|time v0.3.55\n2|itoa v1.0.1\n1|uuid v1.29.3\n\
                       0|codealong-engine v0.1.0 (/a/crates/engine)\n1|uuid v1.29.3 (*)\n1|codealong-unify v0.1.0 (/a/crates/unify) (*)\n";
        assert_eq!(used_only_by(listing, "codealong-unify"), ["time v0.3.55"], "itoa is time's, and uuid the engine's too");
    }
}
