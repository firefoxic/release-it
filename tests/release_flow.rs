use std::{
    fs,
    io::Write,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::atomic::{AtomicU64, Ordering},
};

struct Fixture {
    root: PathBuf,
    work: PathBuf,
    bin: PathBuf,
    log: PathBuf,
    session: PathBuf,
    remote: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        // A per-process counter guarantees a unique root even when the wall
        // clock is too coarse to tell two fixtures apart (as on CI runners),
        // so parallel tests never share — and delete — each other's directory.
        static NEXT_ID: AtomicU64 = AtomicU64::new(0);
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tmp")
            .join(format!("release-flow-{}-{id}", std::process::id()));
        let work = root.join("work");
        let bin = root.join("bin");
        let remote = root.join("origin.git");
        fs::create_dir_all(&work).unwrap();
        fs::create_dir_all(&bin).unwrap();
        let log = root.join("commands.log");
        let session = root.join("npm-session");
        Self {
            root,
            work,
            bin,
            log,
            session,
            remote,
        }
    }

    fn setup(&self) {
        self.script(
            "pnpm",
            r#"#!/bin/sh
printf 'pnpm %s\n' "$*" >> "$CALL_LOG"
case "$1" in
  whoami) if [ -f "$NPM_SESSION" ]; then cat "$NPM_SESSION"; else exit 1; fi ;;
  login)
    if [ "$LOGIN_FAILS" = true ]; then exit 1; fi
    printf 'Confirm login: ' >&2
    read answer || exit 1
    [ "$answer" = yes ] || exit 1
    if [ -f "$FIXTURE_ROOT/empty-session-after-login" ]; then : > "$NPM_SESSION"; else printf 'test-user' > "$NPM_SESSION"; fi
    echo 'login completed'
    ;;
  ls)
    if [ -n "$WORKSPACE_LIST" ] && [ -f "$WORKSPACE_LIST" ]; then cat "$WORKSPACE_LIST"; else printf '%s\n' "$PWD"; fi
    ;;
  -C) cd "$2"; shift 2; set -- "$@"; case "$1" in
    version)
      if [ -f "$FIXTURE_ROOT/fail-version" ]; then echo 'version rejected by fixture' >&2; exit 1; fi
      version="$2"
      sed -i "s/\"version\": \"[^\"]*\"/\"version\": \"$version\"/" package.json
      ;;
    stage)
      if [ -f "$FIXTURE_ROOT/fail-stage" ]; then echo 'stage rejected by fixture' >&2; exit 1; fi
      if [ -f Cargo.toml ]; then sed -n 's/^version = "\([^"]*\)"$/cargo-version-at-stage=\1/p' Cargo.toml >> "$CALL_LOG"; fi
      echo 'Stage ID: stage-123'
      ;;
    *) exit 1 ;;
  esac
    ;;
    version)
    if [ -f "$FIXTURE_ROOT/fail-version" ]; then echo 'version rejected by fixture' >&2; exit 1; fi
    version="$2"
    sed -i "s/\"version\": \"[^\"]*\"/\"version\": \"$version\"/" package.json
    ;;
    stage)
      if [ -f "$FIXTURE_ROOT/fail-stage" ]; then echo 'stage rejected by fixture' >&2; exit 1; fi
      if [ -f Cargo.toml ]; then sed -n 's/^version = "\([^"]*\)"$/cargo-version-at-stage=\1/p' Cargo.toml >> "$CALL_LOG"; fi
      echo 'Stage ID: stage-123'
      ;;
  *) exit 1 ;;
esac
"#,
        );
        self.script(
            "gh",
            r#"#!/bin/sh
if [ "$1" = auth ]; then
  if [ -f "$FIXTURE_ROOT/fail-gh-auth" ]; then echo 'GitHub auth rejected by fixture' >&2; exit 1; fi
  exit 0
fi
if [ -f "$FIXTURE_ROOT/fail-gh-release" ]; then echo 'GitHub release rejected by fixture' >&2; exit 1; fi
printf 'gh %s\n' "$*" >> "$CALL_LOG"
cat >> "$CALL_LOG"
"#,
        );
        run("git", &self.work, &["init", "--initial-branch=main"]);
        run("git", &self.work, &["config", "user.name", "Test User"]);
        run(
            "git",
            &self.work,
            &["config", "user.email", "test@example.com"],
        );
        run("git", &self.work, &["config", "tag.gpgSign", "false"]);
        fs::write(
            self.work.join("package.json"),
            "{\n\t\"name\": \"fixture-package\",\n\t\"version\": \"1.0.0\"\n}\n",
        )
        .unwrap();
        fs::write(
            self.work.join("Cargo.toml"),
            "[package]\nname = \"fixture-package\"\nversion = \"1.0.0\"\nedition = \"2024\"\n",
        )
        .unwrap();
        fs::write(
            self.work.join("CHANGELOG.md"),
            "# Changelog\n\n## [Unreleased]\n\n### Fixed\n\n- Fix the fixture.\n\n[Unreleased]: https://github.com/example/fixture/compare/v1.0.0...HEAD\n",
        )
        .unwrap();
        fs::write(&self.session, "test-user").unwrap();
        run("git", &self.work, &["add", "."]);
        run("git", &self.work, &["commit", "-m", "Initial"]);
        run(
            "git",
            &self.root,
            &["init", "--bare", self.remote.to_str().unwrap()],
        );
        run(
            "git",
            &self.work,
            &["remote", "add", "origin", self.remote.to_str().unwrap()],
        );
        run("git", &self.work, &["push", "-u", "origin", "main"]);
        run("git", &self.work, &["switch", "-c", "release"]);
        run("git", &self.work, &["push", "-u", "origin", "release"]);
    }

    fn script(&self, name: &str, contents: &str) {
        let path = self.bin.join(name);
        fs::write(&path, contents).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn invoke(&self, args: &[&str]) -> Output {
        self.invoke_with_input(args, "")
    }

    fn invoke_with_input(&self, args: &[&str], input: &str) -> Output {
        self.invoke_with_mode(args, input, false)
    }

    fn invoke_with_mode(&self, args: &[&str], input: &str, ci: bool) -> Output {
        self.invoke_with_options(args, input, ci, false)
    }

    fn invoke_with_options(
        &self,
        args: &[&str],
        input: &str,
        ci: bool,
        login_fails: bool,
    ) -> Output {
        self.invoke_configured(args, input, ci, login_fails, true)
    }

    fn invoke_without_github_token(&self, args: &[&str]) -> Output {
        self.invoke_configured(args, "", false, false, false)
    }

    fn invoke_configured(
        &self,
        args: &[&str],
        input: &str,
        ci: bool,
        login_fails: bool,
        has_github_token: bool,
    ) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_release-it"));
        command
            .args(args)
            .current_dir(&self.work)
            .env("PATH", format!("{}:/usr/bin:/bin", self.bin.display()))
            .env("CALL_LOG", &self.log)
            .env("NPM_SESSION", &self.session)
            .env("FIXTURE_ROOT", &self.root)
            .env("HOME", &self.root)
            .env("WORKSPACE_LIST", self.root.join("workspace-dirs"))
            .env("GIT_CONFIG_GLOBAL", self.root.join("gitconfig"))
            .env("LOGIN_FAILS", if login_fails { "true" } else { "false" });
        if has_github_token {
            command.env("GITHUB_TOKEN", "test-token");
        } else {
            command.env_remove("GITHUB_TOKEN");
        }
        if ci {
            command.env("CI", "true");
        } else {
            // GitHub Actions exports CI=true; clear it so "local" tests do not
            // inherit CI mode (--provenance, bot identity, skipped login).
            command.env_remove("CI");
        }
        let mut child = command
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn run(program: &str, cwd: &Path, args: &[&str]) {
    let output = Command::new(program)
        .args(args)
        .current_dir(cwd)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{program} {} failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn set_standalone_release_state(fixture: &Fixture, branch: &str, version: &str, heading: &str) {
    run("git", &fixture.work, &["switch", "-c", branch]);
    fs::write(
        fixture.work.join("package.json"),
        format!("{{\n\t\"name\": \"fixture-package\",\n\t\"version\": \"{version}\"\n}}\n"),
    )
    .unwrap();
    fs::write(
        fixture.work.join("Cargo.toml"),
        format!(
            "[package]\nname = \"fixture-package\"\nversion = \"{version}\"\nedition = \"2024\"\n"
        ),
    )
    .unwrap();
    fs::write(
        fixture.work.join("CHANGELOG.md"),
        format!("# Changelog\n\n## [Unreleased]\n\n{heading}\n\n- Fixture change.\n\n[Unreleased]: https://github.com/example/fixture/compare/v{version}...HEAD\n"),
    )
    .unwrap();
    run("git", &fixture.work, &["add", "."]);
    run(
        "git",
        &fixture.work,
        &["commit", "-m", "Set release fixture state"],
    );
    run("git", &fixture.work, &["push", "-u", "origin", branch]);
}

#[test]
fn executable_help_flags_and_unknown_options_match_the_cli_contract() {
    let fixture = Fixture::new();
    for flag in ["--help", "-h"] {
        let output = fixture.invoke(&[flag]);
        assert!(output.status.success());
        assert!(String::from_utf8_lossy(&output.stdout).contains("USAGE:"));
        assert!(String::from_utf8_lossy(&output.stdout).contains("REQUIREMENTS:"));
        assert!(String::from_utf8_lossy(&output.stdout).contains("BRANCH REQUIREMENTS:"));
        assert!(String::from_utf8_lossy(&output.stdout).contains("VERSION DETECTION:"));
    }

    let output = fixture.invoke(&["--nope"]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("USAGE:"));
    assert!(String::from_utf8_lossy(&output.stderr).contains("Unknown option: --nope"));
}

#[test]
fn version_flag_uses_the_tool_version_through_a_symlinked_binary() {
    let fixture = Fixture::new();
    let symlink = fixture.root.join("release-it-link");
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_release-it"), &symlink).unwrap();
    let output = Command::new(symlink)
        .arg("--version")
        .current_dir(&fixture.work)
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        env!("CARGO_PKG_VERSION")
    );
}

#[test]
fn stable_release_updates_changelog_stages_and_rebases_main() {
    let fixture = Fixture::new();
    fixture.setup();

    let output = fixture.invoke(&[]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let manifest = fs::read_to_string(fixture.work.join("package.json")).unwrap();
    let cargo_manifest = fs::read_to_string(fixture.work.join("Cargo.toml")).unwrap();
    let changelog = fs::read_to_string(fixture.work.join("CHANGELOG.md")).unwrap();
    let log = fs::read_to_string(&fixture.log).unwrap();
    assert!(manifest.contains("\"version\": \"1.0.1\""));
    assert!(cargo_manifest.contains("version = \"1.0.1\""));
    assert!(changelog.contains("## [1.0.1] — "));
    assert!(changelog.contains("compare/v1.0.1...HEAD"));
    assert!(log.contains("pnpm stage publish --access public --tag latest"));
    assert!(log.contains("cargo-version-at-stage=1.0.1"));
    assert!(log.contains("gh release create v1.0.1 --title Release v1.0.1"));
    assert!(String::from_utf8_lossy(&output.stdout).contains("Stage ID: stage-123"));

    let branch =
        String::from_utf8(run_output("git", &fixture.work, &["branch", "--show-current"]).stdout)
            .unwrap();
    assert_eq!(branch.trim(), "main");
    let remote_tag = run_output(
        "git",
        &fixture.work,
        &["ls-remote", "--tags", "origin", "refs/tags/v1.0.1"],
    );
    assert!(
        !String::from_utf8_lossy(&remote_tag.stdout)
            .trim()
            .is_empty()
    );
}

#[test]
fn dry_run_validates_and_reports_without_changing_files() {
    let fixture = Fixture::new();
    fixture.setup();
    let before = fs::read(fixture.work.join("package.json")).unwrap();
    let cargo_before = fs::read(fixture.work.join("Cargo.toml")).unwrap();
    let changelog_before = fs::read(fixture.work.join("CHANGELOG.md")).unwrap();
    let head_before = run_output("git", &fixture.work, &["rev-parse", "HEAD"]);
    let tags_before = run_output("git", &fixture.work, &["tag"]);
    let output = fixture.invoke(&["--dry-run"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("1.0.0 → 1.0.1"));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("@@"), "dry-run should show a unified diff");
    assert!(
        stdout.contains("- Fix the fixture."),
        "dry-run should include release notes"
    );
    assert!(stdout.contains("-[Unreleased]:"));
    assert!(stdout.contains("+## [1.0.1]"));
    assert!(stdout.contains("Cargo.toml package.version to 1.0.1"));
    assert_eq!(fs::read(fixture.work.join("package.json")).unwrap(), before);
    assert_eq!(
        fs::read(fixture.work.join("Cargo.toml")).unwrap(),
        cargo_before
    );
    assert_eq!(
        fs::read(fixture.work.join("CHANGELOG.md")).unwrap(),
        changelog_before
    );
    assert_eq!(
        run_output("git", &fixture.work, &["rev-parse", "HEAD"]).stdout,
        head_before.stdout
    );
    assert_eq!(
        run_output("git", &fixture.work, &["tag"]).stdout,
        tags_before.stdout
    );
    assert!(
        String::from_utf8_lossy(
            &run_output("git", &fixture.work, &["status", "--porcelain"]).stdout
        )
        .trim()
        .is_empty()
    );
    assert_eq!(
        String::from_utf8_lossy(
            &run_output("git", &fixture.work, &["branch", "--show-current"]).stdout
        )
        .trim(),
        "release"
    );
    let log = fs::read_to_string(&fixture.log).unwrap();
    assert!(!log.contains("stage publish"), "dry-run staged a package");
    assert!(
        !log.contains("gh release create"),
        "dry-run created a release"
    );
}

#[test]
fn dry_run_reports_a_broken_changelog_without_modifying_the_repository() {
    let fixture = Fixture::new();
    fixture.setup();
    let path = fixture.work.join("CHANGELOG.md");
    let broken = fs::read_to_string(&path)
        .unwrap()
        .replace("[Unreleased]: ", "[Broken]: ");
    fs::write(&path, broken).unwrap();
    run("git", &fixture.work, &["add", "CHANGELOG.md"]);
    run(
        "git",
        &fixture.work,
        &["commit", "-m", "Remove unreleased link"],
    );
    run("git", &fixture.work, &["push", "origin", "release"]);
    let head_before = run_output("git", &fixture.work, &["rev-parse", "HEAD"]);
    let changelog_before = fs::read(&path).unwrap();

    let output = fixture.invoke(&["--dry-run"]);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("CHANGELOG.md could not be rewritten")
    );
    assert_eq!(fs::read(&path).unwrap(), changelog_before);
    assert_eq!(
        run_output("git", &fixture.work, &["rev-parse", "HEAD"]).stdout,
        head_before.stdout
    );
    let log = fs::read_to_string(&fixture.log).unwrap();
    assert!(!log.contains("stage publish"));
    assert!(!log.contains("gh release create"));
}

#[test]
fn dry_run_without_npm_session_reports_login_without_opening_it() {
    let fixture = Fixture::new();
    fixture.setup();
    fs::remove_file(&fixture.session).unwrap();

    let output = fixture.invoke(&["--dry-run"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("pnpm login — no npm session was found")
    );
    let log = fs::read_to_string(&fixture.log).unwrap();
    assert!(log.contains("pnpm whoami"));
    assert!(!log.contains("pnpm login"));
    assert!(!fixture.session.exists());
}

#[test]
fn dry_run_requires_github_auth_when_no_token_is_set() {
    let fixture = Fixture::new();
    fixture.setup();
    fs::write(fixture.root.join("fail-gh-auth"), "").unwrap();

    let output = fixture.invoke_without_github_token(&["--dry-run"]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("GitHub CLI not authenticated"));
}

#[test]
fn dry_run_prerelease_reports_tags_and_separate_manifest_commit() {
    let fixture = Fixture::new();
    fixture.setup();
    run("git", &fixture.work, &["switch", "-c", "release-beta"]);
    run(
        "git",
        &fixture.work,
        &["push", "-u", "origin", "release-beta"],
    );
    let before = fs::read(fixture.work.join("Cargo.toml")).unwrap();

    let output = fixture.invoke(&["--dry-run"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("gh release create v1.0.1-beta.0"));
    assert!(stdout.contains("--prerelease"));
    assert!(stdout.contains("./Cargo.toml"));
    assert!(stdout.contains(
        "commit the version bump with ./package.json ./Cargo.toml, then commit the changelog"
    ));
    assert!(stdout.contains("git push --no-verify origin refs/tags/v1.0.1-beta.0"));
    assert_eq!(fs::read(fixture.work.join("Cargo.toml")).unwrap(), before);
}

#[test]
fn local_configured_npm_tag_overrides_the_prerelease_suffix() {
    let fixture = Fixture::new();
    fixture.setup();
    run("git", &fixture.work, &["switch", "-c", "release-beta"]);
    run(
        "git",
        &fixture.work,
        &["push", "-u", "origin", "release-beta"],
    );
    fs::write(
        fixture.work.join(".npmrc"),
        "tag = \"shared\" # common prerelease tag\n",
    )
    .unwrap();

    let output = fixture.invoke(&[]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let log = fs::read_to_string(&fixture.log).unwrap();
    assert!(log.contains("pnpm stage publish --access public --tag shared"));
}

#[test]
fn home_npmrc_tag_is_used_when_the_repository_has_no_override() {
    let fixture = Fixture::new();
    fixture.setup();
    run("git", &fixture.work, &["switch", "-c", "release-beta"]);
    run(
        "git",
        &fixture.work,
        &["push", "-u", "origin", "release-beta"],
    );
    fs::write(fixture.root.join(".npmrc"), "tag='shared-home'\n").unwrap();

    let output = fixture.invoke(&[]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let log = fs::read_to_string(&fixture.log).unwrap();
    assert!(log.contains("pnpm stage publish --access public --tag shared-home"));
}

#[test]
fn successful_login_without_a_session_is_reported_as_an_error() {
    let fixture = Fixture::new();
    fixture.setup();
    fs::remove_file(&fixture.session).unwrap();
    fs::write(fixture.root.join("empty-session-after-login"), "").unwrap();

    let output = fixture.invoke_with_input(&[], "yes\n");
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("npm login left no usable session"));
    assert!(
        !fs::read_to_string(&fixture.log)
            .unwrap()
            .contains("pnpm version")
    );
}

#[test]
fn a_failed_npm_stage_stops_before_creating_a_github_release() {
    let fixture = Fixture::new();
    fixture.setup();
    fs::write(fixture.root.join("fail-stage"), "").unwrap();

    let output = fixture.invoke(&[]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("stage rejected by fixture"));
    let log = fs::read_to_string(&fixture.log).unwrap();
    assert!(log.contains("pnpm stage publish"));
    assert!(!log.contains("gh release create"));
}

#[test]
fn a_failed_pnpm_version_does_not_change_cargo_or_changelog() {
    let fixture = Fixture::new();
    fixture.setup();
    fs::write(fixture.root.join("fail-version"), "").unwrap();
    let cargo_before = fs::read(fixture.work.join("Cargo.toml")).unwrap();
    let changelog_before = fs::read(fixture.work.join("CHANGELOG.md")).unwrap();

    let output = fixture.invoke(&[]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("version rejected by fixture"));
    assert_eq!(
        fs::read(fixture.work.join("Cargo.toml")).unwrap(),
        cargo_before
    );
    assert_eq!(
        fs::read(fixture.work.join("CHANGELOG.md")).unwrap(),
        changelog_before
    );
}

#[test]
fn a_failed_github_release_stops_before_fetching_and_switching_branches() {
    let fixture = Fixture::new();
    fixture.setup();
    fs::write(fixture.root.join("fail-gh-release"), "").unwrap();

    let output = fixture.invoke(&[]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("gh release create failed"));
    let branch = run_output("git", &fixture.work, &["branch", "--show-current"]);
    assert_eq!(String::from_utf8_lossy(&branch.stdout).trim(), "release");
}

#[test]
fn ci_dry_run_reports_bot_configuration_without_writing_git_config() {
    let fixture = Fixture::new();
    fixture.setup();
    fs::remove_file(&fixture.session).unwrap();

    let output = fixture.invoke_with_mode(&["--dry-run"], "", true);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("pnpm stage publish --provenance"));
    assert!(!fixture.root.join("gitconfig").exists());
}

#[test]
fn all_private_workspace_packages_are_rejected() {
    let fixture = Fixture::new();
    fixture.setup();
    fs::write(
        fixture.work.join("package.json"),
        "{\n\t\"name\": \"fixture-root\",\n\t\"version\": \"1.0.0\",\n\t\"private\": true\n}\n",
    )
    .unwrap();
    fs::write(
        fixture.work.join("pnpm-workspace.yaml"),
        "packages:\n  - packages/*\n",
    )
    .unwrap();
    let private = fixture.work.join("packages/private");
    fs::create_dir_all(&private).unwrap();
    fs::write(
        private.join("package.json"),
        "{\n\t\"name\": \"private\",\n\t\"version\": \"1.0.0\",\n\t\"private\": true\n}\n",
    )
    .unwrap();
    fs::write(
        fixture.root.join("workspace-dirs"),
        format!("{}\n{}\n", fixture.work.display(), private.display()),
    )
    .unwrap();
    run("git", &fixture.work, &["add", "."]);
    run(
        "git",
        &fixture.work,
        &["commit", "-m", "Create private workspace"],
    );
    run(
        "git",
        &fixture.work,
        &["push", "--force", "origin", "release"],
    );

    let output = fixture.invoke(&[]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("every one of them is private"));
}

#[test]
fn major_changes_below_one_are_capped_to_a_minor_bump() {
    let fixture = Fixture::new();
    fixture.setup();
    fs::write(
        fixture.work.join("package.json"),
        "{\n\t\"name\": \"fixture-package\",\n\t\"version\": \"0.4.0\"\n}\n",
    )
    .unwrap();
    fs::write(
        fixture.work.join("CHANGELOG.md"),
        "# Changelog\n\n## [Unreleased]\n\n### Changed\n\n- Change the fixture.\n\n[Unreleased]: https://github.com/example/fixture/compare/v0.4.0...HEAD\n",
    )
    .unwrap();
    run("git", &fixture.work, &["add", "."]);
    run("git", &fixture.work, &["commit", "-m", "Set pre-1 version"]);
    run(
        "git",
        &fixture.work,
        &["push", "--force", "origin", "release"],
    );

    let output = fixture.invoke(&["--dry-run"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Bumping the minor version instead of the major one"));
    assert!(stdout.contains("0.4.0 → 0.5.0"));
}

#[test]
fn first_major_prerelease_sets_the_version_to_one_point_zero() {
    let fixture = Fixture::new();
    fixture.setup();
    run(
        "git",
        &fixture.work,
        &["switch", "-c", "release-first-major-rc"],
    );
    fs::write(
        fixture.work.join("package.json"),
        "{\n\t\"name\": \"fixture-package\",\n\t\"version\": \"0.4.0\"\n}\n",
    )
    .unwrap();
    fs::write(
        fixture.work.join("Cargo.toml"),
        "[package]\nname = \"fixture-package\"\nversion = \"0.4.0\"\nedition = \"2024\"\n",
    )
    .unwrap();
    fs::write(
        fixture.work.join("CHANGELOG.md"),
        "# Changelog\n\n## [Unreleased]\n\n### Fixed\n\n- Fix the fixture.\n\n[Unreleased]: https://github.com/example/fixture/compare/v0.4.0...HEAD\n",
    )
    .unwrap();
    run("git", &fixture.work, &["add", "."]);
    run(
        "git",
        &fixture.work,
        &["commit", "-m", "Prepare first major prerelease"],
    );
    run(
        "git",
        &fixture.work,
        &["push", "-u", "origin", "release-first-major-rc"],
    );

    let output = fixture.invoke(&[]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let manifest = fs::read_to_string(fixture.work.join("package.json")).unwrap();
    let cargo_manifest = fs::read_to_string(fixture.work.join("Cargo.toml")).unwrap();
    assert!(manifest.contains("\"version\": \"1.0.0-rc.0\""));
    assert!(cargo_manifest.contains("version = \"1.0.0-rc.0\""));
}

#[test]
fn first_major_stable_branch_releases_one_point_zero() {
    let fixture = Fixture::new();
    fixture.setup();
    set_standalone_release_state(&fixture, "release-first-major", "0.4.2", "### Fixed");

    let output = fixture.invoke(&[]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        fs::read_to_string(fixture.work.join("package.json"))
            .unwrap()
            .contains("\"version\": \"1.0.0\"")
    );
    assert!(
        fs::read_to_string(fixture.work.join("Cargo.toml"))
            .unwrap()
            .contains("version = \"1.0.0\"")
    );
    let tags = run_output("git", &fixture.work, &["tag", "--points-at", "HEAD"]);
    assert!(
        String::from_utf8_lossy(&tags.stdout)
            .lines()
            .any(|tag| tag == "v1.0.0")
    );
    let log = fs::read_to_string(&fixture.log).unwrap();
    assert!(log.contains("pnpm stage publish --access public --tag latest"));
    assert!(log.contains("gh release create v1.0.0"));
    assert!(!log.contains("--prerelease"));
}

#[test]
fn first_major_stable_release_follows_a_first_major_prerelease() {
    let fixture = Fixture::new();
    fixture.setup();
    set_standalone_release_state(&fixture, "release-first-major", "1.0.0-rc.2", "### Fixed");

    let output = fixture.invoke(&[]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        fs::read_to_string(fixture.work.join("package.json"))
            .unwrap()
            .contains("\"version\": \"1.0.0\"")
    );
    assert!(
        fs::read_to_string(fixture.work.join("Cargo.toml"))
            .unwrap()
            .contains("version = \"1.0.0\"")
    );
    assert!(
        fs::read_to_string(fixture.work.join("CHANGELOG.md"))
            .unwrap()
            .contains("## [1.0.0] — ")
    );
}

#[test]
fn first_major_named_branch_rejects_an_already_released_major() {
    let fixture = Fixture::new();
    fixture.setup();
    set_standalone_release_state(&fixture, "release-first-major-rc", "1.2.3", "### Fixed");

    let output = fixture.invoke(&[]);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("first major version has already been released (1.2.3)")
    );
    assert!(
        fs::read_to_string(fixture.work.join("package.json"))
            .unwrap()
            .contains("\"version\": \"1.2.3\"")
    );
}

#[test]
fn first_major_dry_run_reports_one_point_zero_without_changing_manifests() {
    let fixture = Fixture::new();
    fixture.setup();
    set_standalone_release_state(&fixture, "release-first-major", "0.4.2", "### Fixed");
    let package_before = fs::read(fixture.work.join("package.json")).unwrap();
    let cargo_before = fs::read(fixture.work.join("Cargo.toml")).unwrap();

    let output = fixture.invoke(&["--dry-run"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("0.4.2 → 1.0.0"));
    assert_eq!(
        fs::read(fixture.work.join("package.json")).unwrap(),
        package_before
    );
    assert_eq!(
        fs::read(fixture.work.join("Cargo.toml")).unwrap(),
        cargo_before
    );
}

#[test]
fn a_major_change_below_one_is_capped_on_a_prerelease_branch() {
    let fixture = Fixture::new();
    fixture.setup();
    set_standalone_release_state(&fixture, "release-beta", "0.4.2", "### Changed");

    let output = fixture.invoke(&[]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        fs::read_to_string(fixture.work.join("package.json"))
            .unwrap()
            .contains("\"version\": \"0.5.0-beta.0\"")
    );
    assert!(
        fs::read_to_string(fixture.work.join("Cargo.toml"))
            .unwrap()
            .contains("version = \"0.5.0-beta.0\"")
    );
}

#[test]
fn unnamed_prerelease_is_staged_with_the_next_dist_tag() {
    let fixture = Fixture::new();
    fixture.setup();
    set_standalone_release_state(&fixture, "release-", "1.0.0", "### Fixed");

    let output = fixture.invoke(&[]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        fs::read_to_string(fixture.work.join("package.json"))
            .unwrap()
            .contains("\"version\": \"1.0.1-0\"")
    );
    assert!(
        fs::read_to_string(&fixture.log)
            .unwrap()
            .contains("pnpm stage publish --access public --tag next")
    );
    assert!(
        fs::read_to_string(&fixture.log)
            .unwrap()
            .contains("gh release create v1.0.1-0")
    );
}

#[test]
fn a_prerelease_branch_push_failure_is_reported_after_local_rollback() {
    let fixture = Fixture::new();
    fixture.setup();
    run("git", &fixture.work, &["switch", "-c", "release-beta"]);
    run(
        "git",
        &fixture.work,
        &["push", "-u", "origin", "release-beta"],
    );
    fixture.script(
        "git",
        r#"#!/bin/sh
if [ "$1" = push ] && [ "$4" = release-beta ]; then
  echo 'prerelease branch push rejected by fixture' >&2
  exit 1
fi
exec /usr/bin/git "$@"
"#,
    );

    let output = fixture.invoke(&[]);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("prerelease branch push rejected by fixture")
    );
    let changelog = fs::read_to_string(fixture.work.join("CHANGELOG.md")).unwrap();
    assert!(changelog.contains("## [Unreleased]"));
    assert!(!changelog.contains("## [1.0.1-beta.0]"));
}

#[test]
fn invalid_cargo_manifest_restores_the_package_version() {
    let fixture = Fixture::new();
    fixture.setup();
    fs::write(
        fixture.work.join("Cargo.toml"),
        "[package\nnot valid toml\n",
    )
    .unwrap();
    run("git", &fixture.work, &["add", "Cargo.toml"]);
    run(
        "git",
        &fixture.work,
        &["commit", "-m", "Break Cargo manifest"],
    );
    run(
        "git",
        &fixture.work,
        &["push", "--force", "origin", "release"],
    );

    let output = fixture.invoke(&[]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("Cargo.toml: invalid TOML"));
    assert!(
        fs::read_to_string(fixture.work.join("package.json"))
            .unwrap()
            .contains("\"version\": \"1.0.0\"")
    );
    assert!(
        !fs::read_to_string(&fixture.log)
            .unwrap()
            .contains("stage publish")
    );
}

#[test]
fn inherited_cargo_version_is_left_untouched() {
    let fixture = Fixture::new();
    fixture.setup();
    let cargo_path = fixture.work.join("Cargo.toml");
    let inherited = "[workspace]\nmembers = [\".\"]\n\n[workspace.package]\nversion = \"1.0.0\"\n\n[package]\nname = \"fixture-package\"\nversion.workspace = true\nedition = \"2024\"\n";
    fs::write(&cargo_path, inherited).unwrap();
    run("git", &fixture.work, &["add", "Cargo.toml"]);
    run(
        "git",
        &fixture.work,
        &["commit", "-m", "Use an inherited Cargo version"],
    );
    run(
        "git",
        &fixture.work,
        &["push", "--force", "origin", "release"],
    );
    let before = fs::read(&cargo_path).unwrap();

    let output = fixture.invoke(&[]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    // The inherited version is not owned by the release: the file is untouched.
    assert_eq!(fs::read(&cargo_path).unwrap(), before);
    assert!(
        fs::read_to_string(fixture.work.join("package.json"))
            .unwrap()
            .contains("\"version\": \"1.0.1\"")
    );
    // The release commit carries the manifest and changelog, but not Cargo.toml.
    let commit_files = run_output(
        "git",
        &fixture.work,
        &["show", "--format=", "--name-only", "HEAD"],
    );
    let commit_files = String::from_utf8_lossy(&commit_files.stdout);
    assert!(commit_files.lines().any(|line| line == "package.json"));
    assert!(!commit_files.lines().any(|line| line == "Cargo.toml"));
    assert!(
        fs::read_to_string(&fixture.log)
            .unwrap()
            .contains("pnpm stage publish")
    );
}

#[test]
fn standalone_release_with_empty_unreleased_section_is_rejected() {
    let fixture = Fixture::new();
    fixture.setup();
    fs::write(
        fixture.work.join("CHANGELOG.md"),
        "# Changelog\n\n## [Unreleased]\n\n[Unreleased]: https://github.com/example/fixture/compare/v1.0.0...HEAD\n",
    )
    .unwrap();
    run("git", &fixture.work, &["add", "CHANGELOG.md"]);
    run(
        "git",
        &fixture.work,
        &["commit", "-m", "Clear unreleased notes"],
    );
    run(
        "git",
        &fixture.work,
        &["push", "--force", "origin", "release"],
    );

    let output = fixture.invoke(&[]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("No changes found in"));
}

#[test]
fn dirty_tracked_files_block_a_release() {
    let fixture = Fixture::new();
    fixture.setup();
    fs::write(fixture.work.join("README.md"), "uncommitted\n").unwrap();

    let output = fixture.invoke(&[]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("working tree is not clean"));
    assert!(
        !fs::read_to_string(&fixture.log)
            .unwrap()
            .contains("pnpm version")
    );
}

#[test]
fn a_repository_without_a_changelog_cannot_be_released() {
    let fixture = Fixture::new();
    fixture.setup();
    fs::remove_file(fixture.work.join("CHANGELOG.md")).unwrap();
    run("git", &fixture.work, &["rm", "CHANGELOG.md"]);
    run("git", &fixture.work, &["commit", "-m", "Remove changelog"]);
    run("git", &fixture.work, &["push", "origin", "release"]);

    let output = fixture.invoke(&[]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("CHANGELOG.md not found"));
    assert!(
        !fs::read_to_string(&fixture.log)
            .unwrap()
            .contains("pnpm version")
    );
}

#[test]
fn dry_run_still_rejects_a_non_release_branch() {
    let fixture = Fixture::new();
    fixture.setup();
    run("git", &fixture.work, &["switch", "main"]);

    let output = fixture.invoke(&["--dry-run"]);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("Release can only be made from 'release*' branches")
    );
    assert!(!fixture.log.exists());
}

#[test]
fn first_major_release_rejects_a_version_after_one_point_zero() {
    let fixture = Fixture::new();
    fixture.setup();
    run(
        "git",
        &fixture.work,
        &["switch", "-c", "release-first-major"],
    );
    let manifest = fixture.work.join("package.json");
    fs::write(
        &manifest,
        "{\n\t\"name\": \"fixture-package\",\n\t\"version\": \"2.0.0\"\n}\n",
    )
    .unwrap();
    run("git", &fixture.work, &["add", "package.json"]);
    run(
        "git",
        &fixture.work,
        &["commit", "-m", "Set released version"],
    );
    run(
        "git",
        &fixture.work,
        &["push", "-u", "origin", "release-first-major"],
    );

    let output = fixture.invoke(&[]);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("first major version has already been released")
    );
    assert!(
        !fs::read_to_string(&fixture.log)
            .unwrap()
            .contains("pnpm version")
    );
}

#[test]
fn release_force_updates_an_existing_remote_tag() {
    let fixture = Fixture::new();
    fixture.setup();
    run("git", &fixture.work, &["tag", "v1.0.1"]);
    run(
        "git",
        &fixture.work,
        &["push", "origin", "refs/tags/v1.0.1"],
    );
    run("git", &fixture.work, &["tag", "-d", "v1.0.1"]);

    let output = fixture.invoke(&[]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let local = run_output("git", &fixture.work, &["rev-parse", "v1.0.1"]);
    let remote = run_output(
        "git",
        &fixture.work,
        &["ls-remote", "origin", "refs/tags/v1.0.1"],
    );
    let local = String::from_utf8_lossy(&local.stdout).trim().to_owned();
    let remote = String::from_utf8_lossy(&remote.stdout)
        .split_whitespace()
        .next()
        .unwrap()
        .to_owned();
    assert_eq!(remote, local);
}

#[test]
fn release_leaves_previous_and_unrelated_tags_unchanged() {
    let fixture = Fixture::new();
    fixture.setup();
    let initial = run_output("git", &fixture.work, &["rev-parse", "HEAD"]);
    for tag in ["v1.0.0", "stable", "gadget@0.4.0"] {
        run("git", &fixture.work, &["tag", tag]);
    }
    run(
        "git",
        &fixture.work,
        &["push", "origin", "refs/tags/v1.0.0"],
    );
    let old_tag = run_output("git", &fixture.work, &["rev-parse", "v1.0.0"]);
    let unrelated = run_output("git", &fixture.work, &["rev-parse", "stable"]);
    assert_eq!(old_tag.stdout, initial.stdout);
    assert_eq!(unrelated.stdout, initial.stdout);

    let output = fixture.invoke(&[]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        run_output("git", &fixture.work, &["rev-parse", "v1.0.0"]).stdout,
        old_tag.stdout
    );
    assert_eq!(
        run_output("git", &fixture.work, &["rev-parse", "stable"]).stdout,
        unrelated.stdout
    );
    assert_eq!(
        run_output("git", &fixture.work, &["rev-parse", "gadget@0.4.0"]).stdout,
        initial.stdout
    );
    let tags = run_output("git", &fixture.work, &["tag"]);
    assert!(
        String::from_utf8_lossy(&tags.stdout)
            .lines()
            .any(|tag| tag == "v1.0.1")
    );
}

#[test]
fn local_login_can_read_from_the_terminal_before_a_release() {
    let fixture = Fixture::new();
    fixture.setup();
    fs::remove_file(&fixture.session).unwrap();

    let output = fixture.invoke_with_input(&[], "yes\n");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read_to_string(&fixture.session).unwrap(), "test-user");
    assert!(String::from_utf8_lossy(&output.stderr).contains("Confirm login:"));
    assert!(String::from_utf8_lossy(&output.stdout).contains("Stage ID: stage-123"));
}

#[test]
fn a_failed_login_stops_before_modifying_the_manifest() {
    let fixture = Fixture::new();
    fixture.setup();
    fs::remove_file(&fixture.session).unwrap();

    let output = fixture.invoke_with_options(&[], "yes\n", false, true);
    assert!(!output.status.success());
    let manifest = fs::read_to_string(fixture.work.join("package.json")).unwrap();
    let cargo_manifest = fs::read_to_string(fixture.work.join("Cargo.toml")).unwrap();
    assert!(manifest.contains("\"version\": \"1.0.0\""));
    assert!(cargo_manifest.contains("version = \"1.0.0\""));
    let log = fs::read_to_string(&fixture.log).unwrap();
    assert!(!log.contains("pnpm version"));
    assert!(!log.contains("stage publish"));
}

#[test]
fn ci_uses_trusted_publishing_and_sets_the_bot_identity() {
    let fixture = Fixture::new();
    fixture.setup();
    fs::remove_file(&fixture.session).unwrap();

    let output = fixture.invoke_with_mode(&[], "", true);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let log = fs::read_to_string(&fixture.log).unwrap();
    assert!(log.contains("stage publish --provenance --access public --tag latest"));
    assert!(!log.contains("pnpm whoami"));
    assert!(!log.contains("pnpm login"));
    assert!(!log.contains("--otp"));
    let gitconfig = fs::read_to_string(fixture.root.join("gitconfig")).unwrap();
    assert!(gitconfig.contains("actions@users.noreply.github.com"));
    assert!(gitconfig.contains("GitHub Actions"));
}

#[test]
fn a_changelog_render_error_restores_the_bumped_manifest() {
    let fixture = Fixture::new();
    fixture.setup();
    let changelog_path = fixture.work.join("CHANGELOG.md");
    let changelog = fs::read_to_string(&changelog_path)
        .unwrap()
        .replace("/compare/v1.0.0...HEAD", "/releases");
    fs::write(&changelog_path, changelog).unwrap();
    run("git", &fixture.work, &["add", "CHANGELOG.md"]);
    run(
        "git",
        &fixture.work,
        &["commit", "-m", "Break compare link"],
    );
    run("git", &fixture.work, &["push", "origin", "release"]);

    let output = fixture.invoke(&[]);
    assert!(!output.status.success());
    let manifest = fs::read_to_string(fixture.work.join("package.json")).unwrap();
    assert!(manifest.contains("\"version\": \"1.0.0\""));
    let status = run_output("git", &fixture.work, &["status", "--porcelain"]);
    assert!(String::from_utf8_lossy(&status.stdout).trim().is_empty());
    let log = fs::read_to_string(&fixture.log).unwrap();
    assert!(!log.contains("stage publish"));
}

#[test]
fn a_missing_unreleased_link_is_reported_and_manifest_is_restored() {
    let fixture = Fixture::new();
    fixture.setup();
    let changelog_path = fixture.work.join("CHANGELOG.md");
    let changelog = fs::read_to_string(&changelog_path)
        .unwrap()
        .lines()
        .filter(|line| !line.starts_with("[Unreleased]: "))
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    fs::write(&changelog_path, changelog).unwrap();
    run("git", &fixture.work, &["add", "CHANGELOG.md"]);
    run(
        "git",
        &fixture.work,
        &["commit", "-m", "Remove unreleased link"],
    );
    run("git", &fixture.work, &["push", "origin", "release"]);

    let output = fixture.invoke(&[]);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("CHANGELOG.md could not be rewritten")
    );
    assert!(String::from_utf8_lossy(&output.stderr).contains("[Unreleased] link not found"));
    assert!(
        fs::read_to_string(fixture.work.join("package.json"))
            .unwrap()
            .contains("\"version\": \"1.0.0\"")
    );
    assert!(
        fs::read_to_string(fixture.work.join("Cargo.toml"))
            .unwrap()
            .contains("version = \"1.0.0\"")
    );
    assert!(
        !fs::read_to_string(&fixture.log)
            .unwrap()
            .contains("stage publish")
    );
}

#[test]
fn a_changelog_heading_with_trailing_space_is_rejected_before_bumping() {
    let fixture = Fixture::new();
    fixture.setup();
    let path = fixture.work.join("CHANGELOG.md");
    let content = fs::read_to_string(&path)
        .unwrap()
        .replace("## [Unreleased]\n", "## [Unreleased] \n");
    fs::write(&path, content).unwrap();
    run("git", &fixture.work, &["add", "CHANGELOG.md"]);
    run(
        "git",
        &fixture.work,
        &["commit", "-m", "Add trailing heading space"],
    );
    run("git", &fixture.work, &["push", "origin", "release"]);

    let output = fixture.invoke(&[]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("No changes found in"));
    assert!(
        fs::read_to_string(fixture.work.join("package.json"))
            .unwrap()
            .contains("\"version\": \"1.0.0\"")
    );
    assert!(
        !fs::read_to_string(&fixture.log)
            .unwrap()
            .contains("pnpm version")
    );
}

#[test]
fn a_rejected_release_branch_push_stops_before_npm_staging() {
    let fixture = Fixture::new();
    fixture.setup();
    fixture.script(
        "git",
        r#"#!/bin/sh
if [ "$1" = push ] && [ "$4" = release ]; then
  echo 'push rejected by fixture' >&2
  exit 1
fi
exec /usr/bin/git "$@"
"#,
    );

    let output = fixture.invoke(&[]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("push rejected by fixture"));
    let log = fs::read_to_string(&fixture.log).unwrap();
    assert!(!log.contains("stage publish"));
    let remote_tag = run_output(
        "git",
        &fixture.work,
        &["ls-remote", "--tags", "origin", "refs/tags/v1.0.1"],
    );
    assert!(
        String::from_utf8_lossy(&remote_tag.stdout)
            .trim()
            .is_empty()
    );
}

#[test]
fn a_real_non_fast_forward_branch_push_stops_the_release() {
    let fixture = Fixture::new();
    fixture.setup();
    let colleague = fixture.root.join("colleague");
    run(
        "git",
        &fixture.root,
        &[
            "clone",
            fixture.remote.to_str().unwrap(),
            colleague.to_str().unwrap(),
        ],
    );
    run("git", &colleague, &["config", "user.name", "Colleague"]);
    run(
        "git",
        &colleague,
        &["config", "user.email", "colleague@example.com"],
    );
    run(
        "git",
        &colleague,
        &["switch", "-c", "release", "--track", "origin/release"],
    );
    run(
        "git",
        &colleague,
        &[
            "commit",
            "--allow-empty",
            "-m",
            "Colleague advanced release branch",
        ],
    );
    run("git", &colleague, &["push", "origin", "release"]);

    let output = fixture.invoke(&[]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("rejected"));
    let log = fs::read_to_string(&fixture.log).unwrap();
    assert!(!log.contains("stage publish"));
    assert!(!log.contains("gh release create"));
    let remote_tag = run_output(
        "git",
        &fixture.work,
        &["ls-remote", "--tags", "origin", "refs/tags/v1.0.1"],
    );
    assert!(
        String::from_utf8_lossy(&remote_tag.stdout)
            .trim()
            .is_empty()
    );
}

#[test]
fn a_missing_remote_stops_before_staging_or_creating_a_release() {
    let fixture = Fixture::new();
    fixture.setup();
    run("git", &fixture.work, &["remote", "remove", "origin"]);

    let output = fixture.invoke(&[]);
    assert!(!output.status.success());
    let log = fs::read_to_string(&fixture.log).unwrap();
    assert!(!log.contains("stage publish"));
    assert!(!log.contains("gh release create"));
}

#[test]
fn prerelease_keeps_the_bump_and_rolls_back_the_changelog_commit() {
    let fixture = Fixture::new();
    fixture.setup();
    run("git", &fixture.work, &["switch", "-c", "release-beta"]);
    run(
        "git",
        &fixture.work,
        &["push", "-u", "origin", "release-beta"],
    );

    let output = fixture.invoke(&[]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let manifest = fs::read_to_string(fixture.work.join("package.json")).unwrap();
    let cargo_manifest = fs::read_to_string(fixture.work.join("Cargo.toml")).unwrap();
    let changelog = fs::read_to_string(fixture.work.join("CHANGELOG.md")).unwrap();
    let log = fs::read_to_string(&fixture.log).unwrap();
    assert!(manifest.contains("\"version\": \"1.0.1-beta.0\""));
    assert!(cargo_manifest.contains("version = \"1.0.1-beta.0\""));
    assert!(!changelog.contains("## [1.0.1-beta.0]"));
    assert!(changelog.contains("- Fix the fixture."));
    assert!(log.contains("pnpm stage publish --access public --tag beta"));

    let branch =
        String::from_utf8(run_output("git", &fixture.work, &["branch", "--show-current"]).stdout)
            .unwrap();
    assert_eq!(branch.trim(), "release-beta");
    let commits = run_output(
        "git",
        &fixture.work,
        &["rev-list", "--count", "HEAD..v1.0.1-beta.0"],
    );
    assert_eq!(String::from_utf8_lossy(&commits.stdout).trim(), "1");
    let files = run_output(
        "git",
        &fixture.work,
        &["show", "--format=", "--name-only", "HEAD"],
    );
    assert!(
        String::from_utf8_lossy(&files.stdout)
            .lines()
            .any(|line| line == "Cargo.toml")
    );
}

#[test]
fn sequential_prereleases_advance_versions_and_keep_each_changelog_tag() {
    let fixture = Fixture::new();
    fixture.setup();
    setup_two_package_workspace(&fixture);
    run("git", &fixture.work, &["switch", "-c", "release-beta"]);
    run(
        "git",
        &fixture.work,
        &["push", "-u", "origin", "release-beta"],
    );

    let first = fixture.invoke(&[]);
    assert!(
        first.status.success(),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    let first_widget_changelog = run_output(
        "git",
        &fixture.work,
        &[
            "show",
            "@scope/widget@1.3.0-beta.0:packages/widget/CHANGELOG.md",
        ],
    );
    let first_gadget_changelog = run_output(
        "git",
        &fixture.work,
        &["show", "gadget@0.4.1-beta.0:packages/gadget/CHANGELOG.md"],
    );
    assert!(String::from_utf8_lossy(&first_widget_changelog.stdout).contains("## [1.3.0-beta.0]"));
    assert!(String::from_utf8_lossy(&first_gadget_changelog.stdout).contains("## [0.4.1-beta.0]"));
    assert!(
        fs::read_to_string(fixture.work.join("packages/widget/CHANGELOG.md"))
            .unwrap()
            .contains("## [Unreleased]")
    );
    assert!(
        fs::read_to_string(fixture.work.join("packages/gadget/CHANGELOG.md"))
            .unwrap()
            .contains("## [Unreleased]")
    );
    assert!(
        fs::read_to_string(fixture.work.join("packages/idle/package.json"))
            .unwrap()
            .contains("\"version\": \"0.0.1\"")
    );
    let first_version_commit = run_output(
        "git",
        &fixture.work,
        &["show", "--format=", "--name-only", "HEAD"],
    );
    let first_version_files = String::from_utf8_lossy(&first_version_commit.stdout);
    assert!(
        first_version_files
            .lines()
            .any(|line| line == "packages/widget/package.json")
    );
    assert!(
        first_version_files
            .lines()
            .any(|line| line == "packages/gadget/package.json")
    );
    assert!(
        !first_version_files
            .lines()
            .any(|line| line.ends_with("CHANGELOG.md"))
    );

    let second = fixture.invoke(&[]);
    assert!(
        second.status.success(),
        "{}",
        String::from_utf8_lossy(&second.stderr)
    );
    let widget_manifest =
        fs::read_to_string(fixture.work.join("packages/widget/package.json")).unwrap();
    let gadget_manifest =
        fs::read_to_string(fixture.work.join("packages/gadget/package.json")).unwrap();
    assert!(widget_manifest.contains("\"version\": \"1.3.0-beta.1\""));
    assert!(gadget_manifest.contains("\"version\": \"0.4.1-beta.1\""));
    let second_widget_changelog = run_output(
        "git",
        &fixture.work,
        &[
            "show",
            "@scope/widget@1.3.0-beta.1:packages/widget/CHANGELOG.md",
        ],
    );
    let second_gadget_changelog = run_output(
        "git",
        &fixture.work,
        &["show", "gadget@0.4.1-beta.1:packages/gadget/CHANGELOG.md"],
    );
    assert!(String::from_utf8_lossy(&second_widget_changelog.stdout).contains("## [1.3.0-beta.1]"));
    assert!(String::from_utf8_lossy(&second_gadget_changelog.stdout).contains("## [0.4.1-beta.1]"));
    assert!(
        fs::read_to_string(fixture.work.join("packages/widget/CHANGELOG.md"))
            .unwrap()
            .contains("## [Unreleased]")
    );
    assert!(
        fs::read_to_string(fixture.work.join("packages/gadget/CHANGELOG.md"))
            .unwrap()
            .contains("## [Unreleased]")
    );
    assert!(
        fs::read_to_string(fixture.work.join("packages/idle/package.json"))
            .unwrap()
            .contains("\"version\": \"0.0.1\"")
    );
    assert!(
        !fs::read_to_string(&fixture.log)
            .unwrap()
            .contains("stage idle")
    );
}

#[test]
fn workspace_releases_only_changed_public_packages_with_scoped_tags() {
    let fixture = Fixture::new();
    fixture.setup();
    fs::write(
        fixture.work.join("package.json"),
        "{\n\t\"name\": \"fixture-root\",\n\t\"version\": \"1.0.0\",\n\t\"private\": true\n}\n",
    )
    .unwrap();
    fs::write(
        fixture.work.join("pnpm-workspace.yaml"),
        "packages:\n  - packages/*\n",
    )
    .unwrap();
    let widget = fixture.work.join("packages/widget");
    let idle = fixture.work.join("packages/idle");
    let private = fixture.work.join("packages/private");
    fs::create_dir_all(&widget).unwrap();
    fs::create_dir_all(&idle).unwrap();
    fs::create_dir_all(&private).unwrap();
    fs::write(
        widget.join("package.json"),
        "{\n\t\"name\": \"@scope/widget\",\n\t\"version\": \"1.0.0\"\n}\n",
    )
    .unwrap();
    fs::write(
        widget.join("CHANGELOG.md"),
        "# Changelog\n\n## [Unreleased]\n\n### Added\n\n- Add a widget.\n\n[Unreleased]: https://github.com/example/fixture/compare/@scope/widget@1.0.0...HEAD\n",
    )
    .unwrap();
    fs::write(
        idle.join("package.json"),
        "{\n\t\"name\": \"idle\",\n\t\"version\": \"0.4.0\"\n}\n",
    )
    .unwrap();
    fs::write(
        idle.join("CHANGELOG.md"),
        "# Changelog\n\n## [Unreleased]\n\n",
    )
    .unwrap();
    fs::write(
        private.join("package.json"),
        "{\n\t\"name\": \"private\",\n\t\"version\": \"1.0.0\",\n\t\"private\": true\n}\n",
    )
    .unwrap();
    fs::write(
        fixture.root.join("workspace-dirs"),
        format!(
            "{}\n{}\n{}\n{}\n",
            fixture.work.display(),
            widget.display(),
            idle.display(),
            private.display()
        ),
    )
    .unwrap();
    run("git", &fixture.work, &["add", "."]);
    run(
        "git",
        &fixture.work,
        &["commit", "-m", "Create workspace fixture"],
    );
    run(
        "git",
        &fixture.work,
        &["push", "--force", "origin", "release"],
    );

    let output = fixture.invoke(&[]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let widget_manifest = fs::read_to_string(widget.join("package.json")).unwrap();
    let widget_changelog = fs::read_to_string(widget.join("CHANGELOG.md")).unwrap();
    let log = fs::read_to_string(&fixture.log).unwrap();
    assert!(widget_manifest.contains("\"version\": \"1.1.0\""));
    assert!(widget_changelog.contains("## [1.1.0] — "));
    assert!(log.contains("@scope/widget@1.1.0"));
    assert!(!log.contains("stage publish idle"));
    assert!(!log.contains("stage publish private"));
}

#[test]
fn stable_workspace_release_updates_multiple_packages_in_one_commit() {
    let fixture = Fixture::new();
    fixture.setup();
    setup_two_package_workspace(&fixture);

    let output = fixture.invoke(&[]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let widget = fixture.work.join("packages/widget");
    let gadget = fixture.work.join("packages/gadget");
    assert!(
        fs::read_to_string(widget.join("package.json"))
            .unwrap()
            .contains("\"version\": \"1.3.0\"")
    );
    assert!(
        fs::read_to_string(gadget.join("package.json"))
            .unwrap()
            .contains("\"version\": \"0.4.1\"")
    );
    assert!(
        fs::read_to_string(widget.join("CHANGELOG.md"))
            .unwrap()
            .contains("## [1.3.0] — ")
    );
    assert!(
        fs::read_to_string(gadget.join("CHANGELOG.md"))
            .unwrap()
            .contains("## [0.4.1] — ")
    );
    assert!(
        fs::read_to_string(fixture.work.join("packages/idle/package.json"))
            .unwrap()
            .contains("\"version\": \"0.0.1\"")
    );
    assert!(
        fs::read_to_string(widget.join("CHANGELOG.md"))
            .unwrap()
            .contains("compare/@scope/widget@1.2.3...@scope/widget@1.3.0")
    );
    assert!(
        fs::read_to_string(gadget.join("CHANGELOG.md"))
            .unwrap()
            .contains("compare/gadget@0.4.0...gadget@0.4.1")
    );

    let commit_files = run_output(
        "git",
        &fixture.work,
        &["show", "--format=", "--name-only", "HEAD"],
    );
    let commit_files = String::from_utf8_lossy(&commit_files.stdout);
    for path in [
        "packages/widget/package.json",
        "packages/widget/CHANGELOG.md",
        "packages/gadget/package.json",
        "packages/gadget/CHANGELOG.md",
    ] {
        assert!(
            commit_files.lines().any(|line| line == path),
            "missing {path} in release commit: {commit_files}"
        );
    }
    let commit_subject = run_output("git", &fixture.work, &["log", "-1", "--format=%s"]);
    assert_eq!(
        String::from_utf8_lossy(&commit_subject.stdout).trim(),
        "@scope/widget@1.3.0, gadget@0.4.1"
    );

    let local_tags = run_output("git", &fixture.work, &["tag", "--points-at", "HEAD"]);
    let mut local_tags: Vec<_> = String::from_utf8_lossy(&local_tags.stdout)
        .lines()
        .map(str::to_owned)
        .collect();
    local_tags.sort();
    assert_eq!(local_tags, ["@scope/widget@1.3.0", "gadget@0.4.1"]);

    let log = fs::read_to_string(&fixture.log).unwrap();
    assert!(log.contains("pnpm -C packages/widget stage publish --access public --tag latest"));
    assert!(log.contains("pnpm -C packages/gadget stage publish --access public --tag latest"));
    assert!(log.contains("gh release create @scope/widget@1.3.0"));
    assert!(log.contains("gh release create gadget@0.4.1"));
    assert!(log.contains("- Add a widget."));
    assert!(log.contains("- Fix a gadget."));
    assert!(!log.contains("stage idle"));
    let branch = run_output("git", &fixture.work, &["branch", "--show-current"]);
    assert_eq!(String::from_utf8_lossy(&branch.stdout).trim(), "main");
    let remote_main = run_output("git", &fixture.work, &["rev-parse", "origin/main"]);
    let release_branch = run_output("git", &fixture.work, &["rev-parse", "release"]);
    assert_eq!(
        String::from_utf8_lossy(&remote_main.stdout).trim(),
        String::from_utf8_lossy(&release_branch.stdout).trim()
    );
}

#[test]
fn first_major_workspace_release_sets_every_changed_package_to_one_point_zero() {
    let fixture = Fixture::new();
    fixture.setup();
    setup_two_package_workspace(&fixture);
    run(
        "git",
        &fixture.work,
        &["switch", "-c", "release-first-major"],
    );
    for (path, old_version, new_version) in [
        ("packages/widget", "1.2.3", "0.9.0"),
        ("packages/gadget", "0.4.0", "0.2.0"),
    ] {
        let package = fixture.work.join(path);
        let manifest = fs::read_to_string(package.join("package.json"))
            .unwrap()
            .replace(old_version, new_version);
        fs::write(package.join("package.json"), manifest).unwrap();
        let changelog = fs::read_to_string(package.join("CHANGELOG.md"))
            .unwrap()
            .replace(old_version, new_version);
        fs::write(package.join("CHANGELOG.md"), changelog).unwrap();
    }
    run("git", &fixture.work, &["add", "."]);
    run(
        "git",
        &fixture.work,
        &["commit", "-m", "Prepare first-major workspace"],
    );
    run(
        "git",
        &fixture.work,
        &["push", "-u", "origin", "release-first-major"],
    );

    let output = fixture.invoke(&[]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        fs::read_to_string(fixture.work.join("packages/widget/package.json"))
            .unwrap()
            .contains("\"version\": \"1.0.0\"")
    );
    assert!(
        fs::read_to_string(fixture.work.join("packages/gadget/package.json"))
            .unwrap()
            .contains("\"version\": \"1.0.0\"")
    );
    let tags = run_output("git", &fixture.work, &["tag", "--points-at", "HEAD"]);
    let tags = String::from_utf8_lossy(&tags.stdout);
    assert!(tags.lines().any(|tag| tag == "@scope/widget@1.0.0"));
    assert!(tags.lines().any(|tag| tag == "gadget@1.0.0"));
}

#[test]
fn first_major_workspace_release_refuses_if_any_package_is_past_one_point_zero() {
    let fixture = Fixture::new();
    fixture.setup();
    setup_two_package_workspace(&fixture);
    run(
        "git",
        &fixture.work,
        &["switch", "-c", "release-first-major"],
    );
    run(
        "git",
        &fixture.work,
        &["push", "-u", "origin", "release-first-major"],
    );

    let output = fixture.invoke(&[]);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("first major version has already been released (1.2.3)")
    );
    assert!(
        !fs::read_to_string(&fixture.log)
            .unwrap()
            .contains("stage publish")
    );
}

#[test]
fn a_broken_workspace_changelog_rolls_back_every_package_bump() {
    let fixture = Fixture::new();
    fixture.setup();
    setup_two_package_workspace(&fixture);
    let gadget_changelog = fixture.work.join("packages/gadget/CHANGELOG.md");
    let broken = fs::read_to_string(&gadget_changelog)
        .unwrap()
        .replace("/compare/gadget@0.4.0...HEAD", "/releases");
    fs::write(&gadget_changelog, broken).unwrap();
    run(
        "git",
        &fixture.work,
        &["add", "packages/gadget/CHANGELOG.md"],
    );
    run(
        "git",
        &fixture.work,
        &["commit", "-m", "Break the gadget changelog link"],
    );
    run("git", &fixture.work, &["push", "origin", "release"]);

    let output = fixture.invoke(&[]);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("packages/gadget/CHANGELOG.md could not be rewritten")
    );
    assert!(
        fs::read_to_string(fixture.work.join("packages/widget/package.json"))
            .unwrap()
            .contains("\"version\": \"1.2.3\"")
    );
    assert!(
        fs::read_to_string(fixture.work.join("packages/gadget/package.json"))
            .unwrap()
            .contains("\"version\": \"0.4.0\"")
    );
    assert!(
        String::from_utf8_lossy(
            &run_output("git", &fixture.work, &["status", "--porcelain"]).stdout
        )
        .trim()
        .is_empty()
    );
    let log = fs::read_to_string(&fixture.log).unwrap();
    assert!(!log.contains("stage publish"));
    assert!(!log.contains("gh release create"));
}

#[test]
fn workspace_dry_run_previews_every_changed_package_without_writing() {
    let fixture = Fixture::new();
    fixture.setup();
    setup_two_package_workspace(&fixture);
    let head_before = run_output("git", &fixture.work, &["rev-parse", "HEAD"]);
    let widget_before = fs::read(fixture.work.join("packages/widget/package.json")).unwrap();
    let gadget_before = fs::read(fixture.work.join("packages/gadget/package.json")).unwrap();

    let output = fixture.invoke(&["--dry-run"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("pnpm -C packages/widget version 1.3.0 --no-git-tag-version"));
    assert!(stdout.contains("pnpm -C packages/gadget version 0.4.1 --no-git-tag-version"));
    assert!(stdout.contains("packages/widget/CHANGELOG.md would change"));
    assert!(stdout.contains("packages/gadget/CHANGELOG.md would change"));
    assert!(stdout.contains("gh release create @scope/widget@1.3.0"));
    assert!(stdout.contains("gh release create gadget@0.4.1"));
    assert_eq!(
        fs::read(fixture.work.join("packages/widget/package.json")).unwrap(),
        widget_before
    );
    assert_eq!(
        fs::read(fixture.work.join("packages/gadget/package.json")).unwrap(),
        gadget_before
    );
    assert_eq!(
        run_output("git", &fixture.work, &["rev-parse", "HEAD"]).stdout,
        head_before.stdout
    );
    assert!(
        String::from_utf8_lossy(
            &run_output("git", &fixture.work, &["status", "--porcelain"]).stdout
        )
        .trim()
        .is_empty()
    );
    let log = fs::read_to_string(&fixture.log).unwrap();
    assert!(!log.contains("stage publish"));
    assert!(!log.contains("gh release create"));
}

#[test]
fn workspace_dry_run_shows_correct_pnpm_command_and_changelog_diff() {
    let fixture = Fixture::new();
    fixture.setup();
    fs::write(
        fixture.work.join("package.json"),
        "{\n\t\"name\": \"fixture-root\",\n\t\"version\": \"1.0.0\",\n\t\"private\": true\n}\n",
    )
    .unwrap();
    fs::write(
        fixture.work.join("pnpm-workspace.yaml"),
        "packages:\n  - packages/*\n",
    )
    .unwrap();
    let widget = fixture.work.join("packages/widget");
    fs::create_dir_all(&widget).unwrap();
    fs::write(
        widget.join("package.json"),
        "{\n\t\"name\": \"@scope/widget\",\n\t\"version\": \"1.0.0\"\n}\n",
    )
    .unwrap();
    fs::write(widget.join("CHANGELOG.md"), "# Changelog\n\n## [Unreleased]\n\n### Fixed\n\n- Fix widget.\n\n[Unreleased]: https://github.com/example/fixture/compare/@scope/widget@1.0.0...HEAD\n").unwrap();
    fs::write(
        fixture.root.join("workspace-dirs"),
        format!("{}\n{}\n", fixture.work.display(), widget.display()),
    )
    .unwrap();
    run("git", &fixture.work, &["add", "."]);
    run("git", &fixture.work, &["commit", "-m", "Create workspace"]);
    run(
        "git",
        &fixture.work,
        &["push", "--force", "origin", "release"],
    );

    let output = fixture.invoke(&["--dry-run"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("pnpm -C packages/widget version 1.0.1 --no-git-tag-version"),
        "{stdout}"
    );
    assert!(
        stdout.contains("@@"),
        "dry-run should show a unified diff: {stdout}"
    );
    assert!(stdout.contains("+## [1.0.1]"), "{stdout}");
}

#[test]
fn workspace_with_public_packages_but_no_unreleased_changes_is_rejected() {
    let fixture = Fixture::new();
    fixture.setup();
    fs::write(
        fixture.work.join("package.json"),
        "{\n\t\"name\": \"fixture-root\",\n\t\"version\": \"1.0.0\",\n\t\"private\": true\n}\n",
    )
    .unwrap();
    fs::write(
        fixture.work.join("pnpm-workspace.yaml"),
        "packages:\n  - packages/*\n",
    )
    .unwrap();
    let idle = fixture.work.join("packages/idle");
    fs::create_dir_all(&idle).unwrap();
    fs::write(
        idle.join("package.json"),
        "{\n\t\"name\": \"idle\",\n\t\"version\": \"1.0.0\"\n}\n",
    )
    .unwrap();
    fs::write(
        idle.join("CHANGELOG.md"),
        "# Changelog\n\n## [Unreleased]\n\n",
    )
    .unwrap();
    fs::write(
        fixture.root.join("workspace-dirs"),
        format!("{}\n{}\n", fixture.work.display(), idle.display()),
    )
    .unwrap();
    run("git", &fixture.work, &["add", "."]);
    run(
        "git",
        &fixture.work,
        &["commit", "-m", "Create empty workspace"],
    );
    run(
        "git",
        &fixture.work,
        &["push", "--force", "origin", "release"],
    );

    let output = fixture.invoke(&[]);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("No package has changes in its CHANGELOG.md [Unreleased] section")
    );
}

fn setup_two_package_workspace(fixture: &Fixture) {
    fs::write(
        fixture.work.join("package.json"),
        "{\n\t\"name\": \"fixture-root\",\n\t\"version\": \"1.0.0\",\n\t\"private\": true\n}\n",
    )
    .unwrap();
    fs::write(
        fixture.work.join("pnpm-workspace.yaml"),
        "packages:\n  - packages/*\n",
    )
    .unwrap();
    fs::remove_file(fixture.work.join("CHANGELOG.md")).unwrap();

    let widget = fixture.work.join("packages/widget");
    let gadget = fixture.work.join("packages/gadget");
    let idle = fixture.work.join("packages/idle");
    fs::create_dir_all(&widget).unwrap();
    fs::create_dir_all(&gadget).unwrap();
    fs::create_dir_all(&idle).unwrap();
    fs::write(
        widget.join("package.json"),
        "{\n\t\"name\": \"@scope/widget\",\n\t\"version\": \"1.2.3\"\n}\n",
    )
    .unwrap();
    fs::write(
        widget.join("CHANGELOG.md"),
        "# Changelog\n\n## [Unreleased]\n\n### Added\n\n- Add a widget.\n\n[Unreleased]: https://github.com/example/fixture/compare/@scope/widget@1.2.3...HEAD\n",
    )
    .unwrap();
    fs::write(
        gadget.join("package.json"),
        "{\n\t\"name\": \"gadget\",\n\t\"version\": \"0.4.0\"\n}\n",
    )
    .unwrap();
    fs::write(
        gadget.join("CHANGELOG.md"),
        "# Changelog\n\n## [Unreleased]\n\n### Fixed\n\n- Fix a gadget.\n\n[Unreleased]: https://github.com/example/fixture/compare/gadget@0.4.0...HEAD\n",
    )
    .unwrap();
    fs::write(
        idle.join("package.json"),
        "{\n\t\"name\": \"idle\",\n\t\"version\": \"0.0.1\"\n}\n",
    )
    .unwrap();
    fs::write(
        idle.join("CHANGELOG.md"),
        "# Changelog\n\n## [Unreleased]\n\n[Unreleased]: https://github.com/example/fixture/compare/idle@0.0.1...HEAD\n",
    )
    .unwrap();
    fs::write(
        fixture.root.join("workspace-dirs"),
        format!(
            "{}\n{}\n{}\n{}\n",
            fixture.work.display(),
            widget.display(),
            gadget.display(),
            idle.display()
        ),
    )
    .unwrap();
    run("git", &fixture.work, &["add", "."]);
    run(
        "git",
        &fixture.work,
        &["commit", "-m", "Create two-package workspace"],
    );
    run(
        "git",
        &fixture.work,
        &["push", "--force", "origin", "release"],
    );
}

fn run_output(program: &str, cwd: &Path, args: &[&str]) -> Output {
    let output = Command::new(program)
        .args(args)
        .current_dir(cwd)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{program} {} failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}
