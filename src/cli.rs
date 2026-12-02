use crate::{model::App, process::package_field};
use std::env;

const HELP: &str = r#"
📦 Bump, stage and release new version for npm package using pnpm

USAGE:
    release-it [OPTIONS]

OPTIONS:
    -h, --help     Show this help message
    -v, --version  Show current version
    -n, --dry-run  Report what a release would do, changing nothing

REQUIREMENTS:
    • Node.js
    • pnpm 12.18.0 or later
    • Linux x86_64 with glibc
    • Git repository with proper remote setup
    • GitHub CLI (gh) must be installed: https://cli.github.com

BRANCH REQUIREMENTS:
    • Must be on a branch starting with “release”
    • “release”                    → stable release          (e.g., 1.1.0)
    • “release-first-major”        → the first major release (1.0.0)
    • “release-first-major-<name>” → its prerelease          (e.g., 1.0.0-rc.0)
    • “release-alpha”              → prerelease              (e.g., 1.0.0-alpha.0)
    • “release-beta”               → prerelease              (e.g., 1.0.0-beta.0)
    • “release-rc”                 → release candidate       (e.g., 1.0.0-rc.0)
    • or another prerelease name, even...
    • “release-”                   → unnamed prerelease      (e.g., 1.0.0-0)

VERSION DETECTION:
    • ### Changed → major version bump
    • ### Added   → minor version bump
    • ### Fixed   → patch version bump

    Below 1.0.0, ### Changed bumps the minor version instead: breaking
    changes are expected there. Cut 1.0.0 from “release-first-major”
    (or its prereleases from “release-first-major-<name>”),
    which go to the first major whatever the headings say.

    No other heading is recognized. See the README for how the remaining
    Keep a Changelog headings fold into these three.

PNPM WORKSPACES:
    In a pnpm workspace every package keeps its own CHANGELOG.md,
    and every non-private package with entries under [Unreleased]
    is released — with its own version, a “<name>@<version>” tag,
    its own staged npm package and GitHub release — in one commit.
    Packages with an empty [Unreleased] section are left alone;
    the root is never released.
    The compare link in a package changelog names its tag:
    …/compare/<name>@1.2.3...HEAD

AUTHENTICATION:
    • Local: Checks the npm session and runs 'pnpm login' when there is none
    • CI: Uses npm trusted publishing for staged publishing
    • Approve each staged package with 'pnpm stage approve <stage-id>';
      approval requires an OTP
    • GitHub Release: Requires 'gh auth login' or GITHUB_TOKEN

EXAMPLES:
    release-it                          # Stage the package for approval
    release-it --dry-run                # Preview without releasing
    GITHUB_TOKEN=... release-it         # With GitHub release
    gh auth login && release-it         # GitHub auth via CLI

"#;

#[derive(Debug, PartialEq, Eq)]
enum Action {
    Help,
    Version,
    Release { dry_run: bool },
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Action, String> {
    let mut dry_run = false;
    for arg in args {
        match arg.as_str() {
            "-h" | "--help" => return Ok(Action::Help),
            "-v" | "--version" => return Ok(Action::Version),
            "-n" | "--dry-run" => dry_run = true,
            _ => return Err(arg),
        }
    }
    Ok(Action::Release { dry_run })
}

fn version(executable: Option<std::path::PathBuf>) -> String {
    executable
        .and_then(|exe| {
            exe.ancestors()
                .find_map(|dir| package_field(dir, "version").ok())
        })
        .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_owned())
}

pub(crate) fn run() {
    let action = match parse_args(env::args().skip(1)) {
        Ok(action) => action,
        Err(arg) => {
            print!("{HELP}");
            eprintln!("Error: Unknown option: {arg}");
            std::process::exit(1)
        }
    };
    let dry_run = match action {
        Action::Help => {
            print!("{HELP}");
            return;
        }
        Action::Version => {
            println!("{}", version(env::current_exe().ok()));
            return;
        }
        Action::Release { dry_run } => dry_run,
    };
    let result = App::new(dry_run).and_then(|mut app| app.release());
    if let Err(e) = result {
        eprintln!("\x1b[0;31mError: {e}\x1b[0m");
        std::process::exit(1)
    }
}

#[cfg(test)]
mod tests {
    use super::{Action, HELP, parse_args, version};

    #[test]
    fn help_contains_usage_and_requirements() {
        assert!(HELP.contains("USAGE:"));
        assert!(HELP.contains("--dry-run"));
        assert!(HELP.contains("Linux x86_64 with glibc"));
        assert!(HELP.contains("BRANCH REQUIREMENTS:"));
        assert!(HELP.contains("VERSION DETECTION:"));
        assert!(HELP.contains("PNPM WORKSPACES:"));
    }

    #[test]
    fn arguments_select_help_version_or_dry_run() {
        assert_eq!(parse_args(["--help".into()]), Ok(Action::Help));
        assert_eq!(parse_args(["-v".into()]), Ok(Action::Version));
        assert_eq!(
            parse_args(["--dry-run".into()]),
            Ok(Action::Release { dry_run: true })
        );
        assert_eq!(
            parse_args(Vec::<String>::new()),
            Ok(Action::Release { dry_run: false })
        );
    }

    #[test]
    fn first_help_or_version_option_short_circuits_later_arguments() {
        assert_eq!(
            parse_args(["--help".into(), "--unknown".into()]),
            Ok(Action::Help)
        );
        assert_eq!(
            parse_args(["--version".into(), "--unknown".into()]),
            Ok(Action::Version)
        );
    }

    #[test]
    fn unknown_argument_is_returned_for_the_cli_error() {
        assert_eq!(parse_args(["--unknown".into()]), Err("--unknown".into()));
    }

    #[test]
    fn version_uses_nearest_package_manifest_and_cargo_fallback() {
        assert_eq!(
            version(std::env::current_exe().ok()),
            env!("CARGO_PKG_VERSION")
        );
        assert_eq!(
            version(Some(std::path::PathBuf::from(
                "/path/without/a/package/manifest/release-it"
            ))),
            env!("CARGO_PKG_VERSION")
        );
    }
}
