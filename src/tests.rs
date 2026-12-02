use crate::{
    changelog::{date, notes_and_bump, render_changelog},
    model::{Bump, ReleaseType},
    version::{next_version, parse_branch, semver},
};

#[test]
fn branch_parsing() {
    assert_eq!(
        parse_branch("release-first-major-rc").unwrap(),
        (ReleaseType::Named, "rc".into(), true)
    );
    assert_eq!(
        parse_branch("release-").unwrap(),
        (ReleaseType::Unnamed, "".into(), false)
    );
    assert_eq!(
        parse_branch("release").unwrap(),
        (ReleaseType::Stable, "".into(), false)
    );
    assert_eq!(
        parse_branch("release-first-major").unwrap(),
        (ReleaseType::Stable, "".into(), true)
    );
    assert_eq!(
        parse_branch("release-first-major-").unwrap(),
        (ReleaseType::Unnamed, "".into(), true)
    );
    assert_eq!(
        parse_branch("releasecanary").unwrap(),
        (ReleaseType::Named, "releasecanary".into(), false)
    );
    assert!(parse_branch("main").is_err());
}

#[test]
fn headings_are_exact_and_ordered() {
    let (n, b) = notes_and_bump(
        "## [Unreleased]\n\n### Fixed\n\n### Added\n",
        "CHANGELOG.md",
    )
    .unwrap();
    assert!(n.contains("### Fixed"));
    assert_eq!(b, Bump::Minor);
    assert!(notes_and_bump("## [Unreleased]\n\n### Other\n", "CHANGELOG.md").is_err());
    assert!(
        notes_and_bump(
            "## [Unreleased]\n\n  ### Fixed\n\n- Indented heading.\n",
            "CHANGELOG.md"
        )
        .is_err()
    );
    assert_eq!(
        notes_and_bump(
            "## [Unreleased]\n\n### Fixed\n### Added\n### Changed\n",
            "CHANGELOG.md"
        )
        .unwrap()
        .1,
        Bump::Major
    );
    assert!(
        notes_and_bump(
            "## [Unreleased]\n\n### Added later\n\n- mention ### Fixed in text\n",
            "CHANGELOG.md"
        )
        .is_err()
    );
}

#[test]
fn notes_preserve_indentation_on_the_first_content_line() {
    let (notes, _) = notes_and_bump(
        "## [Unreleased]\n\n### Added\n\n  - Indented entry.\n",
        "CHANGELOG.md",
    )
    .unwrap();
    assert!(notes.contains("  - Indented entry."));
}

#[test]
fn prerelease_tracks_increment() {
    assert_eq!(
        next_version(
            "1.2.0-beta.0",
            Bump::Patch,
            ReleaseType::Named,
            "beta",
            false
        )
        .unwrap(),
        "1.2.0-beta.1"
    );
    assert_eq!(
        next_version(
            "1.2.0-alpha.0",
            Bump::Patch,
            ReleaseType::Named,
            "beta",
            false
        )
        .unwrap(),
        "1.2.0-beta.0"
    );
    assert_eq!(
        next_version("0.4.0", Bump::Minor, ReleaseType::Named, "beta", false).unwrap(),
        "0.5.0-beta.0"
    );
    assert_eq!(
        next_version("1.2.0-beta.4", Bump::Patch, ReleaseType::Stable, "", false).unwrap(),
        "1.2.0"
    );
    assert_eq!(
        next_version("1.0.0-rc.0", Bump::Major, ReleaseType::Stable, "", true).unwrap(),
        "1.0.0"
    );
    assert_eq!(
        next_version("1.0.0", Bump::Major, ReleaseType::Named, "rc", true).unwrap(),
        "1.0.0-rc.0"
    );
    assert_eq!(
        next_version("1.0.0-alpha.1", Bump::Patch, ReleaseType::Named, "rc", true).unwrap(),
        "1.0.0-rc.0"
    );
}

#[test]
fn switching_prerelease_track_keeps_the_pending_core() {
    // Intentional change from the Bash tool: moving a prerelease to another
    // track (alpha → beta) keeps the pending release's core instead of
    // bumping it. `pnpm version pre{patch,minor,major}` used to bump the core.
    assert_eq!(
        next_version(
            "1.2.0-alpha.0",
            Bump::Patch,
            ReleaseType::Named,
            "beta",
            false
        )
        .unwrap(),
        "1.2.0-beta.0"
    );
    assert_eq!(
        next_version(
            "1.2.0-alpha.0",
            Bump::Minor,
            ReleaseType::Named,
            "beta",
            false
        )
        .unwrap(),
        "1.2.0-beta.0"
    );
    assert_eq!(
        next_version(
            "1.2.0-alpha.0",
            Bump::Major,
            ReleaseType::Named,
            "beta",
            false
        )
        .unwrap(),
        "1.2.0-beta.0"
    );
}

#[test]
fn stable_bumps_cover_all_semver_components() {
    for (bump, expected) in [
        (Bump::Major, "3.0.0"),
        (Bump::Minor, "2.4.0"),
        (Bump::Patch, "2.3.5"),
    ] {
        assert_eq!(
            next_version("2.3.4", bump, ReleaseType::Stable, "", false).unwrap(),
            expected
        );
    }
}

#[test]
fn unnamed_and_first_major_prereleases_increment_their_tracks() {
    assert_eq!(
        next_version("2.3.4", Bump::Patch, ReleaseType::Unnamed, "", false).unwrap(),
        "2.3.5-0"
    );
    assert_eq!(
        next_version("2.3.4-0", Bump::Patch, ReleaseType::Unnamed, "", false).unwrap(),
        "2.3.4-1"
    );
    assert_eq!(
        next_version("1.0.0-rc.0", Bump::Patch, ReleaseType::Named, "rc", true).unwrap(),
        "1.0.0-rc.1"
    );
    assert_eq!(
        next_version("1.0.0-0", Bump::Patch, ReleaseType::Unnamed, "", true).unwrap(),
        "1.0.0-1"
    );
}

#[test]
fn changelog_links_rewrite() {
    let s = "## [Unreleased]\n\n### Fixed\n- fix\n\n[Unreleased]: https://github.com/a/b/compare/v1.0.0...HEAD\n";
    let r = render_changelog(s, "1.0.1", "v", "2026–11–27").unwrap();
    assert!(r.contains("## [1.0.1] — 2026–11–27"));
    assert!(r.contains("compare/v1.0.1...HEAD"));
}

#[test]
fn changelog_render_requires_both_anchors_and_handles_workspace_tags() {
    let changelog = "## [Unreleased]\n\n### Added\n- feature\n\n[Unreleased]: https://github.com/example/repo/compare/@scope/widget@0.9.0...HEAD\n";
    let rendered = render_changelog(changelog, "1.0.0", "@scope/widget@", "2026–11–27").unwrap();
    assert!(rendered.contains(
        "[1.0.0]: https://github.com/example/repo/compare/@scope/widget@0.9.0...@scope/widget@1.0.0"
    ));
    assert!(render_changelog("# Changelog\n", "1.0.0", "v", "2026–11–27").is_err());
    assert!(render_changelog("## [Unreleased]\n", "1.0.0", "v", "2026–11–27").is_err());
}

#[test]
fn changelog_render_matches_the_full_stable_release_format() {
    let input = "# Changelog\n\n## [Unreleased]\n\n### Added\n\n- A brand new thing.\n\n## [1.2.3]\u{a0}— 2026–01–01\n\n### Fixed\n\n- An older fix.\n\n[Unreleased]: https://github.com/acme/widget/compare/v1.2.3...HEAD\n[1.2.3]: https://github.com/acme/widget/releases/tag/v1.2.3\n";
    let expected = "# Changelog\n\n## [Unreleased]\n\n## [1.3.0]\u{a0}— 2026–08–31\n\n### Added\n\n- A brand new thing.\n\n## [1.2.3]\u{a0}— 2026–01–01\n\n### Fixed\n\n- An older fix.\n\n[Unreleased]: https://github.com/acme/widget/compare/v1.3.0...HEAD\n[1.3.0]: https://github.com/acme/widget/compare/v1.2.3...v1.3.0\n[1.2.3]: https://github.com/acme/widget/releases/tag/v1.2.3\n";
    assert_eq!(
        render_changelog(input, "1.3.0", "v", "2026–08–31").unwrap(),
        expected
    );
}

#[test]
fn changelog_render_handles_the_first_release_without_prior_headings() {
    let input = "# Changelog\n\n## [Unreleased]\n\n### Added\n\n- The first feature.\n\n[Unreleased]: https://github.com/acme/widget/compare/v0.0.0...HEAD\n[0.0.0]: https://github.com/acme/widget/releases/tag/v0.0.0\n";
    let expected = "# Changelog\n\n## [Unreleased]\n\n## [0.1.0]\u{a0}— 2026–08–31\n\n### Added\n\n- The first feature.\n\n[Unreleased]: https://github.com/acme/widget/compare/v0.1.0...HEAD\n[0.1.0]: https://github.com/acme/widget/compare/v0.0.0...v0.1.0\n[0.0.0]: https://github.com/acme/widget/releases/tag/v0.0.0\n";
    assert_eq!(
        render_changelog(input, "0.1.0", "v", "2026–08–31").unwrap(),
        expected
    );
}

#[test]
fn changelog_render_moves_prerelease_compare_links_with_the_track() {
    let input = "## [Unreleased]\n\n### Added\n\n- A feature.\n\n[Unreleased]: https://github.com/acme/widget/compare/v1.0.0-beta.0...HEAD\n";
    let rendered = render_changelog(input, "1.0.0-beta.1", "v", "2026–08–31").unwrap();
    assert!(rendered.contains("## [1.0.0-beta.1]\u{a0}— 2026–08–31"));
    assert!(
        rendered
            .contains("[Unreleased]: https://github.com/acme/widget/compare/v1.0.0-beta.1...HEAD")
    );
    assert!(rendered.contains(
        "[1.0.0-beta.1]: https://github.com/acme/widget/compare/v1.0.0-beta.0...v1.0.0-beta.1"
    ));
}

#[test]
fn changelog_date_uses_the_required_en_dash_format() {
    let today = date();
    let parts: Vec<_> = today.split('–').collect();
    assert_eq!(parts.len(), 3);
    assert_eq!(parts[0].len(), 4);
    assert_eq!(parts[1].len(), 2);
    assert_eq!(parts[2].len(), 2);
    assert!(
        parts
            .iter()
            .all(|part| part.chars().all(|ch| ch.is_ascii_digit()))
    );
}

#[test]
fn changelog_notes_stop_at_the_next_release_and_preserve_paragraphs() {
    let changelog = "## [Unreleased]\n\n### Added\n\n- first paragraph\n\n- second paragraph\n\n## [1.0.0] — old\n\n### Fixed\n- old change\n";
    let (notes, bump) = notes_and_bump(changelog, "CHANGELOG.md").unwrap();
    assert_eq!(bump, Bump::Minor);
    assert!(notes.contains("first paragraph\n\n- second paragraph"));
    assert!(!notes.contains("old change"));
}

#[test]
fn empty_unreleased_section_is_detected_separately() {
    let (notes, _) = notes_and_bump(
        "## [Unreleased]\n\n[Unreleased]: https://example.test/compare/v1.0.0...HEAD\n",
        "CHANGELOG.md",
    )
    .unwrap();
    assert!(notes.is_empty());
}

#[test]
fn changelog_rejects_an_unparseable_compare_link() {
    let changelog =
        "## [Unreleased]\n\n### Fixed\n- fix\n\n[Unreleased]: https://example.test/releases\n";
    assert!(render_changelog(changelog, "1.0.1", "v", "2026–11–27").is_err());
    // A marker that is present but not followed by `...HEAD` is a distinct
    // failure path from a missing marker.
    let no_head = "## [Unreleased]\n\n### Fixed\n- fix\n\n[Unreleased]: https://example.test/compare/v1.0.0\n";
    assert!(render_changelog(no_head, "1.0.1", "v", "2026–11–27").is_err());
    assert!(semver("1.0.0-").is_err());
    assert!(semver("1.0.0-beta+").is_err());
}
