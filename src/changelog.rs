use crate::{Result, error, model::Bump, version::semver};

pub(crate) fn notes_and_bump(changelog: &str, path: &str) -> Result<(String, Bump)> {
    let lines: Vec<&str> = changelog.lines().collect();
    let Some(header) = lines.iter().position(|l| *l == "## [Unreleased]") else {
        return Ok((String::new(), Bump::Patch));
    };
    let start = header + 1;
    let end = lines[start..]
        .iter()
        .position(|l| l.starts_with("## [") || (l.starts_with('[') && l.contains("]: ")))
        .map(|i| start + i)
        .unwrap_or(lines.len());
    let first_content = lines[start..end]
        .iter()
        .position(|line| !line.trim().is_empty())
        .map(|offset| start + offset)
        .unwrap_or(end);
    let body = lines[first_content..end].join("\n");
    if body.trim().is_empty() {
        return Ok((String::new(), Bump::Patch));
    }
    let bump = if body.lines().any(|l| l == "### Changed") {
        Bump::Major
    } else if body.lines().any(|l| l == "### Added") {
        Bump::Minor
    } else if body.lines().any(|l| l == "### Fixed") {
        Bump::Patch
    } else {
        return error(format!(
            "{path} Unreleased section is empty or does not follow the expected format."
        ));
    };
    Ok((body, bump))
}

pub(crate) fn render_changelog(
    input: &str,
    version: &str,
    prefix: &str,
    date: &str,
) -> Result<String> {
    let mut out = String::new();
    let mut header = false;
    let mut link = false;
    for line in input.lines() {
        if line == "## [Unreleased]" {
            out.push_str(line);
            out.push_str("\n\n## [");
            out.push_str(version);
            out.push_str("] — ");
            out.push_str(date);
            out.push('\n');
            header = true;
            continue;
        }
        if let Some(rest) = line.strip_prefix("[Unreleased]: ") {
            let marker = format!("/compare/{prefix}");
            let pos = rest
                .find(&marker)
                .ok_or_else(|| format!("Could not parse [Unreleased] link: {line}"))?;
            let base = &rest[..pos + marker.len()];
            let previous = &rest[pos + marker.len()..];
            let previous = previous
                .strip_suffix("...HEAD")
                .ok_or_else(|| format!("Could not parse [Unreleased] link: {line}"))?;
            semver(previous)?;
            out.push_str(&format!("[Unreleased]: {base}{version}...HEAD\n[{version}]: {base}{previous}...{prefix}{version}\n"));
            link = true;
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    if !header {
        return error("Error: ## [Unreleased] header not found");
    }
    if !link {
        return error("Error: [Unreleased] link not found");
    }
    Ok(out)
}

pub(crate) fn date() -> String {
    let dt = time::OffsetDateTime::now_local().unwrap_or_else(|_| time::OffsetDateTime::now_utc());
    let format = time::format_description::parse_borrowed::<3>("[year]–[month]–[day]")
        .expect("valid date format");
    dt.format(&format).unwrap_or_else(|_| "1970–01–01".into())
}
