//! A program's version, as it says it itself: read out of what `--version` prints, and ordered,
//! so one copy of a program can be told from a newer one.

/// The version `printed` names: its first word that starts with a digit, without a `v` before it
/// (`codex-cli 0.177.3`, `opencode v2.0.16`, `2.1.358 (Claude Code)`, `2026.12.15-99da7c2`).
pub fn said(printed: &str) -> Option<&str> {
    printed.split_whitespace().find_map(|w| {
        let w = w.strip_prefix('v').unwrap_or(w);
        w.as_bytes().first().is_some_and(u8::is_ascii_digit).then_some(w)
    })
}

/// A SemVer version, ordered so final releases beat prereleases of the same tuple and numeric
/// prerelease parts compare numerically. Cursor's are a day and a build's hash
/// (`2026.12.15-99da7c2`), which go by the day: which of two builds of one day is the later, the
/// hash doesn't say.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    major: u64,
    minor: u64,
    patch: u64,
    release: bool,
    pre: Vec<(u8, u64, String)>,
}

impl Version {
    /// The version in what a program printed (`said`), or in a version alone.
    pub fn parse(printed: &str) -> Option<Version> {
        let token = said(printed)?;
        let no_build = token.split_once('+').map_or(token, |(c, _)| c);
        let (core, pre_str) = no_build.split_once('-').map_or((no_build, None), |(c, p)| (c, Some(p)));
        let mut nums = core.split('.');
        let major = nums.next()?.parse().ok()?;
        let minor = nums.next()?.parse().ok()?;
        let patch = nums.next()?.parse().ok()?;
        if nums.next().is_some() {
            return None;
        }
        let pre = pre_str
            .map(|p| {
                p.split('.')
                    .map(|part| match part.parse::<u64>() {
                        Ok(n) => (0, n, String::new()),
                        Err(_) => (1, 0, part.to_string()),
                    })
                    .collect()
            })
            .unwrap_or_default();
        Some(Version { major, minor, patch, release: pre_str.is_none(), pre })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_version_out_of_what_each_program_prints() {
        for (printed, version) in [("codex-cli 0.177.3", "0.177.3"), ("2.1.358 (Claude Code)", "2.1.358"), ("opencode v2.0.16\n", "2.0.16"), ("1.6.4", "1.6.4"), ("2026.12.15-99da7c2", "2026.12.15-99da7c2")] {
            assert_eq!(said(printed), Some(version), "{printed}");
            assert!(Version::parse(printed).is_some(), "{printed}");
        }
        assert_eq!(said("no version here"), None);
        assert_eq!(Version::parse("1.2"), None);
        assert_eq!(Version::parse("1.2.3.4"), None);
    }

    #[test]
    fn a_later_version_is_greater() {
        let v = |s: &str| Version::parse(s).unwrap();
        assert!(v("0.180.0") > v("0.177.3"));
        assert!(v("2.1.10") > v("2.1.9"), "as numbers, not letters");
        assert!(v("0.181.0") > v("0.181.0-alpha.3"), "a release is after its prereleases");
        assert!(v("0.181.0-alpha.1") > v("0.180.0"));
        assert!(v("0.171.0-alpha.13.2") > v("0.171.0-alpha.2.9"));
        assert!(v("0.171.0-beta.1") > v("0.171.0-alpha.99"));
        assert!(v("2026.12.23-045d656") > v("2026.12.15-99da7c2"));
        assert!(v("1.2.3+build5") == v("1.2.3"));
    }
}
