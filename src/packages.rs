use crate::{
    Result,
    changelog::notes_and_bump,
    error,
    model::{App, Bump, Package},
    note,
    process::{checked, json, package_field},
    version::{next_version, semver},
};
use serde_json::Value;
use std::{fs, path::PathBuf};

impl App {
    pub(crate) fn discover(&mut self) -> Result<()> {
        let listed = checked(
            "pnpm",
            &["ls", "-r", "--depth", "-1", "--parseable"],
            &self.root,
        )
        .unwrap_or_default();
        let dirs: Vec<PathBuf> = listed
            .lines()
            .map(PathBuf::from)
            .filter(|d| d.canonicalize().ok() != self.root.canonicalize().ok())
            .collect();
        if dirs.is_empty() {
            self.packages.push(self.read_package(PathBuf::from("."))?);
            return Ok(());
        }
        self.mono = true;
        let mut publishable = vec![];
        let mut public_packages = 0;
        for d in dirs {
            let rel = d.strip_prefix(&self.root).unwrap_or(&d).to_path_buf();
            let private = json(&d.join("package.json"))
                .ok()
                .and_then(|v| v.get("private").and_then(Value::as_bool))
                .unwrap_or(false);
            if !private {
                public_packages += 1;
                let changelog = fs::read_to_string(d.join("CHANGELOG.md"))
                    .map_err(|_| format!("{} not found", d.join("CHANGELOG.md").display()))?;
                if notes_and_bump(&changelog, &d.join("CHANGELOG.md").display().to_string())?
                    .0
                    .is_empty()
                {
                    continue;
                }
                publishable.push(self.read_package(rel)?);
            }
        }
        if public_packages == 0 {
            return error(
                "The workspace has no publishable packages: every one of them is private.",
            );
        }
        if publishable.is_empty() {
            return error("No package has changes in its CHANGELOG.md [Unreleased] section");
        }
        self.packages = publishable;
        note(format!(
            "pnpm workspace with {} publishable package(s): {}",
            self.packages.len(),
            self.packages
                .iter()
                .map(|p| p.dir.display().to_string())
                .collect::<Vec<_>>()
                .join(" ")
        ));
        Ok(())
    }

    fn read_package(&self, dir: PathBuf) -> Result<Package> {
        let abs = self.root.join(&dir);
        let ch = abs.join("CHANGELOG.md");
        if !ch.is_file() {
            return error(format!("{} not found", ch.display()));
        }
        let content = fs::read_to_string(&ch).map_err(|e| e.to_string())?;
        let (notes, mut bump) = notes_and_bump(&content, &ch.display().to_string())?;
        if notes.is_empty() {
            return error(format!(
                "No changes found in {} [Unreleased] section",
                ch.display()
            ));
        }
        let name = package_field(&abs, "name")?;
        let current = package_field(&abs, "version")?;
        let (major, _, _, _) = semver(&current)?;
        if self.first_major {
            if major != 0 && !current.starts_with("1.0.0-") {
                return error(format!(
                    "The first major version has already been released ({current}). Release from the 'release' branch instead."
                ));
            }
            note(format!(
                "Releasing the first major version from '{}'.",
                self.branch
            ));
            bump = Bump::Major;
        } else if major == 0 && bump == Bump::Major {
            note(format!(
                "Bumping the minor version instead of the major one: {current} is below 1.0.0. Release from 'release-first-major' to cut 1.0.0."
            ));
            bump = Bump::Minor;
        }
        Ok(Package {
            dir,
            name,
            notes,
            bump,
            current,
            version: String::new(),
            tag: String::new(),
        })
    }

    pub(crate) fn version_packages(&mut self) -> Result<()> {
        let status = checked(
            "git",
            &["status", "--porcelain", "--", ".", ":(exclude).npmrc"],
            &self.root,
        )?;
        if !status.is_empty() {
            return error(
                "The working tree is not clean. Commit or stash the changes, then release again.",
            );
        }
        for p in &mut self.packages {
            p.version = next_version(
                &p.current,
                p.bump,
                self.kind,
                &self.suffix,
                self.first_major,
            )?;
            p.tag = format!(
                "{}{}",
                if self.mono {
                    format!("{}@", p.name)
                } else {
                    "v".into()
                },
                p.version
            );
            note(format!("  {} → {}", p.current, p.version));
        }
        Ok(())
    }
}
