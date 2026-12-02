use crate::{
    Error, Result,
    auth::npmrc_tag,
    changelog::{date, render_changelog},
    error,
    model::{App, ReleaseType},
    note,
    process::{checked, command, passthrough, pnpm, tag_prefix},
    version::parse_branch,
};
use similar::TextDiff;
use std::{
    env, fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};
use toml_edit::{DocumentMut, Item, value};

impl App {
    pub(crate) fn new(dry: bool) -> Result<Self> {
        let root = env::current_dir().map_err(|e| e.to_string())?;
        let branch = checked("git", &["branch", "--show-current"], &root)?;
        let (kind, suffix, first_major) = parse_branch(&branch)?;
        Ok(Self {
            root,
            branch,
            kind,
            suffix,
            first_major,
            dry,
            mono: false,
            packages: vec![],
        })
    }

    pub(crate) fn release(&mut self) -> Result<()> {
        if self.dry {
            note("Dry run — nothing will be written, pushed or staged.")
        }
        crate::auth::authenticate(self)?;
        self.discover()?;
        self.version_packages()?;
        if self.dry {
            if Command::new("gh").arg("--version").output().is_err() {
                return error(
                    "GitHub CLI (gh) is required but not installed. Install from: https://cli.github.com",
                );
            }
            if env::var("CI").as_deref() != Ok("true")
                && env::var("GITHUB_TOKEN").unwrap_or_default().is_empty()
                && command("gh", &["auth", "status"], &self.root)
                    .map(|out| !out.status.success())
                    .unwrap_or(true)
            {
                return error(
                    "GitHub CLI not authenticated. Run 'gh auth login' or set GITHUB_TOKEN environment variable.",
                );
            }
            let npm_tag = if self.kind == ReleaseType::Stable {
                "latest".to_owned()
            } else {
                npmrc_tag().unwrap_or_else(|| {
                    if self.kind == ReleaseType::Unnamed {
                        "next".into()
                    } else {
                        self.suffix.clone()
                    }
                })
            };
            for p in &self.packages {
                let ch = fs::read_to_string(self.root.join(&p.dir).join("CHANGELOG.md"))
                    .map_err(|e| e.to_string())?;
                let rendered = render_changelog(&ch, &p.version, &tag_prefix(self, p), &date())
                    .map_err(|e| {
                        format!(
                            "{}/CHANGELOG.md could not be rewritten: {e}",
                            p.dir.display()
                        )
                    })?;
                let diff = TextDiff::from_lines(&ch, &rendered)
                    .unified_diff()
                    .context_radius(1)
                    .header("a/CHANGELOG.md", "b/CHANGELOG.md")
                    .to_string();
                note(format!(
                    "→ {}/CHANGELOG.md would change:\n{diff}",
                    p.dir.display()
                ));
                note(format!("→ release notes for {}:\n{}", p.tag, p.notes));
                note(format!(
                    "→ pnpm {}version {} --no-git-tag-version",
                    if self.mono {
                        format!("-C {} ", p.dir.display())
                    } else {
                        String::new()
                    },
                    p.version
                ));
                if cargo_manifest_version_is_literal(&self.root.join(&p.dir).join("Cargo.toml")) {
                    note(format!(
                        "→ update {}/Cargo.toml package.version to {}",
                        p.dir.display(),
                        p.version
                    ));
                }
                note(format!(
                    "→ pnpm {}stage publish{} --access public --tag {} ({})",
                    if self.mono {
                        format!("-C {} ", p.dir.display())
                    } else {
                        String::new()
                    },
                    if env::var("CI").as_deref() == Ok("true") {
                        " --provenance"
                    } else {
                        ""
                    },
                    npm_tag,
                    p.tag,
                ));
                note(format!(
                    "→ gh release create {} --title \"Release {}\"{}",
                    p.tag,
                    p.tag,
                    if self.kind == ReleaseType::Stable {
                        ""
                    } else {
                        " --prerelease"
                    }
                ));
            }
            if self.kind != ReleaseType::Stable {
                note(format!(
                    "→ commit the version bump with {}, then commit the changelog with {}",
                    self.packages
                        .iter()
                        .flat_map(|p| {
                            let dir = self.root.join(&p.dir);
                            let mut files = vec![format!("{}/package.json", p.dir.display())];
                            if cargo_manifest_version_is_literal(&dir.join("Cargo.toml")) {
                                files.push(format!("{}/Cargo.toml", p.dir.display()));
                            }
                            files
                        })
                        .collect::<Vec<_>>()
                        .join(" "),
                    self.packages
                        .iter()
                        .map(|p| format!("{}/CHANGELOG.md", p.dir.display()))
                        .collect::<Vec<_>>()
                        .join(" ")
                ));
                for p in &self.packages {
                    note(format!("→ git push --no-verify origin refs/tags/{}", p.tag));
                }
                note("→ after release, reset the branch to the version bump and push it");
            } else {
                note(
                    "→ commit the version and changelog together, push the release branch and tags, fetch all, then rebase and push main",
                );
                for p in &self.packages {
                    note(format!("→ git tag {}", p.tag));
                }
            }
            return Ok(());
        }
        for p in &self.packages {
            let args = vec![
                "version".into(),
                p.version.clone(),
                "--no-git-tag-version".into(),
            ];
            pnpm(self, p, &args)?;
            if let Err(e) =
                sync_cargo_version(&self.root.join(&p.dir).join("Cargo.toml"), &p.version)
            {
                self.restore_version_manifests();
                return error(e);
            }
        }
        let mut changelogs = Vec::new();
        for p in &self.packages {
            let path = self.root.join(&p.dir).join("CHANGELOG.md");
            let rendered = fs::read_to_string(&path)
                .map_err(|e| Error::from(e.to_string()))
                .and_then(|text| {
                    render_changelog(&text, &p.version, &tag_prefix(self, p), &date())
                });
            let output = match rendered {
                Ok(value) => value,
                Err(e) => {
                    self.restore_version_manifests();
                    return error(format!("{} could not be rewritten: {e}", path.display()));
                }
            };
            changelogs.push((path, output));
        }
        for (path, text) in &changelogs {
            fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))?;
        }
        let prerelease = self.kind != ReleaseType::Stable;
        let msg = if self.mono {
            self.packages
                .iter()
                .map(|p| p.tag.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        } else {
            self.packages[0].version.clone()
        };
        if prerelease {
            self.git_add_commit(true, false, &msg)?;
            self.git_add_commit(false, true, "Update CHANGELOG.md")?;
        } else {
            self.git_add_commit(true, true, &msg)?;
        }
        for p in &self.packages {
            passthrough("git", &["tag", &p.tag], &self.root)?;
        }
        if !prerelease {
            passthrough(
                "git",
                &["push", "--no-verify", "origin", &self.branch],
                &self.root,
            )?;
        }
        for p in &self.packages {
            let remote_ref = format!("refs/tags/{}", p.tag);
            let exists = command(
                "git",
                &["ls-remote", "--exit-code", "--tags", "origin", &remote_ref],
                &self.root,
            )
            .map(|o| o.status.success())
            .unwrap_or(false);
            let mut args = vec!["push", "--no-verify"];
            if exists {
                args.push("--force");
            }
            args.extend(["origin", &remote_ref]);
            passthrough("git", &args, &self.root)?;
        }
        let npm_tag = if !prerelease {
            "latest".to_owned()
        } else {
            npmrc_tag().unwrap_or_else(|| {
                if self.kind == ReleaseType::Unnamed {
                    "next".into()
                } else {
                    self.suffix.clone()
                }
            })
        };
        for p in &self.packages {
            let mut args = vec!["stage".into(), "publish".into()];
            if env::var("CI").as_deref() == Ok("true") {
                args.push("--provenance".into())
            }
            args.extend([
                "--access".into(),
                "public".into(),
                "--tag".into(),
                npm_tag.clone(),
            ]);
            pnpm(self, p, &args)?;
        }
        note("Packages staged on npm. Approve each staged version to make it publicly available.");
        for p in &self.packages {
            if env::var("CI").as_deref() != Ok("true")
                && env::var("GITHUB_TOKEN").unwrap_or_default().is_empty()
                && command("gh", &["auth", "status"], &self.root)
                    .map(|o| !o.status.success())
                    .unwrap_or(true)
            {
                return error(
                    "GitHub CLI not authenticated. Run 'gh auth login' or set GITHUB_TOKEN environment variable.",
                );
            }
            let mut c = Command::new("gh");
            c.args([
                "release",
                "create",
                &p.tag,
                "--title",
                &format!("Release {}", p.tag),
                "--notes-file",
                "-",
            ]);
            if prerelease {
                c.arg("--prerelease");
            }
            c.current_dir(&self.root).stdin(Stdio::piped());
            let mut child = c
                .spawn()
                .map_err(|e| format!("GitHub CLI (gh) is required but not installed: {e}"))?;
            child
                .stdin
                .take()
                .ok_or_else(|| "gh release create: stdin unavailable".to_owned())?
                .write_all(p.notes.as_bytes())
                .map_err(|e| e.to_string())?;
            if !child.wait().map_err(|e| e.to_string())?.success() {
                return error("gh release create failed");
            }
        }
        passthrough("git", &["fetch", "--all"], &self.root)?;
        if prerelease {
            passthrough("git", &["reset", "--hard", "HEAD~1"], &self.root)?;
            passthrough(
                "git",
                &["push", "--no-verify", "origin", &self.branch],
                &self.root,
            )?;
        } else {
            passthrough("git", &["switch", "main"], &self.root)?;
            passthrough("git", &["rebase", &self.branch], &self.root)?;
            passthrough(
                "git",
                &["push", "--no-verify", "origin", "main"],
                &self.root,
            )?;
        }
        Ok(())
    }

    fn git_add_commit(&self, manifests: bool, changelogs: bool, msg: &str) -> Result<()> {
        let mut args = vec!["add".to_owned()];
        for p in &self.packages {
            if manifests {
                args.push(
                    self.root
                        .join(&p.dir)
                        .join("package.json")
                        .to_string_lossy()
                        .into_owned(),
                );
                let cargo = self.root.join(&p.dir).join("Cargo.toml");
                if cargo_manifest_version_is_literal(&cargo) {
                    args.push(cargo.to_string_lossy().into_owned());
                }
            }
            if changelogs {
                args.push(
                    self.root
                        .join(&p.dir)
                        .join("CHANGELOG.md")
                        .to_string_lossy()
                        .into_owned(),
                );
            }
        }
        checked(
            "git",
            &args.iter().map(String::as_str).collect::<Vec<_>>(),
            &self.root,
        )?;
        passthrough("git", &["commit", "-m", msg, "-n"], &self.root)?;
        Ok(())
    }

    fn restore_version_manifests(&self) {
        let files: Vec<String> = self
            .packages
            .iter()
            .flat_map(|pkg| {
                let dir = self.root.join(&pkg.dir);
                [dir.join("package.json"), dir.join("Cargo.toml")]
            })
            .filter(|path| path.is_file())
            .map(|path| path.to_string_lossy().into_owned())
            .collect();
        let refs: Vec<&str> = files.iter().map(String::as_str).collect();
        let mut args = vec!["checkout", "--"];
        args.extend(refs);
        let _ = checked("git", &args, &self.root);
    }
}

fn sync_cargo_version(manifest: &Path, version: &str) -> Result<()> {
    if !manifest.is_file() {
        return Ok(());
    }
    let source =
        fs::read_to_string(manifest).map_err(|e| format!("{}: {e}", manifest.display()))?;
    let mut document = source
        .parse::<DocumentMut>()
        .map_err(|e| format!("{}: invalid TOML: {e}", manifest.display()))?;
    let Some(package) = document.get_mut("package") else {
        return Ok(());
    };
    // Only a literal `version = "x.y.z"` is owned by the release. An inherited
    // version (`package.version = true` / `version.workspace = true`) is managed
    // elsewhere and must be left untouched.
    let literal = package
        .as_table()
        .and_then(|t| t.get("version"))
        .and_then(Item::as_str)
        .is_some();
    if !literal {
        return Ok(());
    }
    package["version"] = value(version);
    fs::write(manifest, document.to_string())
        .map_err(|e| Error::from(format!("{}: {e}", manifest.display())))
}

/// Whether `manifest` exists and declares a literal string `package.version`
/// (as opposed to an inherited one). Used to decide whether a release owns the
/// Cargo version and should rewrite, list, or announce it.
fn cargo_manifest_version_is_literal(manifest: &Path) -> bool {
    if !manifest.is_file() {
        return false;
    }
    fs::read_to_string(manifest)
        .ok()
        .and_then(|source| source.parse::<DocumentMut>().ok())
        .map(|document| {
            document
                .get("package")
                .and_then(Item::as_table)
                .and_then(|t| t.get("version"))
                .and_then(Item::as_str)
                .is_some()
        })
        .unwrap_or(false)
}
