use crate::{
    Result, error,
    model::{Bump, ReleaseType},
};

pub(crate) fn parse_branch(name: &str) -> Result<(ReleaseType, String, bool)> {
    if !name.starts_with("release") {
        return error(format!(
            "Release can only be made from 'release*' branches. Current branch: {name}"
        ));
    }
    if name == "release" {
        return Ok((ReleaseType::Stable, String::new(), false));
    }
    if let Some(rest) = name.strip_prefix("release-first-major") {
        if rest.is_empty() {
            return Ok((ReleaseType::Stable, String::new(), true));
        }
        if let Some(suffix) = rest.strip_prefix('-') {
            return Ok((
                if suffix.is_empty() {
                    ReleaseType::Unnamed
                } else {
                    ReleaseType::Named
                },
                suffix.to_owned(),
                true,
            ));
        }
    }
    if let Some(suffix) = name.strip_prefix("release-") {
        return Ok((
            if suffix.is_empty() {
                ReleaseType::Unnamed
            } else {
                ReleaseType::Named
            },
            suffix.to_owned(),
            false,
        ));
    }
    let suffix = name.strip_prefix("release-").unwrap_or(name).to_owned();
    Ok((ReleaseType::Named, suffix, false))
}

pub(crate) fn semver(v: &str) -> Result<(u64, u64, u64, String)> {
    let version =
        ::semver::Version::parse(v).map_err(|_| format!("Invalid semantic version: {v}"))?;
    Ok((
        version.major,
        version.minor,
        version.patch,
        version.pre.to_string(),
    ))
}

pub(crate) fn next_version(
    current: &str,
    bump: Bump,
    kind: ReleaseType,
    suffix: &str,
    first: bool,
) -> Result<String> {
    let (mut a, mut b, mut c, pre) = semver(current)?;
    if first {
        if kind == ReleaseType::Stable {
            return Ok("1.0.0".into());
        }
        let track = if kind == ReleaseType::Named {
            suffix
        } else {
            ""
        };
        let prefix = if track.is_empty() {
            "1.0.0-".to_owned()
        } else {
            format!("1.0.0-{track}.")
        };
        if current.starts_with(&prefix) {
            let n = current[prefix.len()..].parse::<u64>().unwrap_or(0) + 1;
            return Ok(format!("{prefix}{n}"));
        }
        return Ok(if track.is_empty() {
            "1.0.0-0".into()
        } else {
            format!("{prefix}0")
        });
    }
    if kind != ReleaseType::Stable {
        let track = if kind == ReleaseType::Named {
            suffix
        } else {
            ""
        };
        let prefix = if track.is_empty() {
            "".to_owned()
        } else {
            format!("{track}.")
        };
        let expected = if track.is_empty() {
            format!("{a}.{b}.{c}-")
        } else {
            format!("{a}.{b}.{c}-{prefix}")
        };
        if current.starts_with(&expected) {
            let tail = &current[expected.len()..];
            if let Ok(n) = tail.parse::<u64>() {
                return Ok(format!("{expected}{}", n + 1));
            }
        }
        // A prerelease on another track already carries the pending release's
        // version. Changing alpha to beta/rc changes the label, not its core.
        if pre.is_empty() {
            match bump {
                Bump::Major => {
                    a += 1;
                    b = 0;
                    c = 0
                }
                Bump::Minor => {
                    b += 1;
                    c = 0
                }
                Bump::Patch => c += 1,
            }
        }
        return Ok(if track.is_empty() {
            format!("{a}.{b}.{c}-0")
        } else {
            format!("{a}.{b}.{c}-{track}.0")
        });
    }
    if pre.is_empty() || bump != Bump::Patch {
        match bump {
            Bump::Major => {
                a += 1;
                b = 0;
                c = 0
            }
            Bump::Minor => {
                b += 1;
                c = 0
            }
            Bump::Patch => c += 1,
        }
    }
    Ok(format!("{a}.{b}.{c}"))
}
