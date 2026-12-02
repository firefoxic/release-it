use crate::{
    Result, error,
    model::App,
    note,
    process::{checked, passthrough, run},
};
use std::{env, fs, path::PathBuf};

pub(crate) fn authenticate(self_: &App) -> Result<()> {
    if env::var("CI").as_deref() == Ok("true") {
        for (k, v) in [
            ("user.email", "actions@users.noreply.github.com"),
            ("user.name", "GitHub Actions"),
        ] {
            run(
                self_,
                "git",
                &["config".into(), "--global".into(), k.into(), v.into()],
                &self_.root,
            )?;
        }
        return Ok(());
    }
    if let Ok(user) = checked("pnpm", &["whoami"], &self_.root)
        && !user.is_empty()
    {
        note(format!("Logged in to npm as {user}."));
        return Ok(());
    }
    if self_.dry {
        note("→ pnpm login — no npm session was found");
        return Ok(());
    }
    note("No npm session found — logging in first.");
    passthrough("pnpm", &["login"], &self_.root)
        .map_err(|_| "npm login failed. Run 'pnpm login', then release again.".to_owned())?;
    let user = checked("pnpm", &["whoami"], &self_.root)?;
    if user.is_empty() {
        return error("npm login left no usable session. Run 'pnpm login', then release again.");
    }
    note(format!("Logged in to npm as {user}."));
    Ok(())
}

pub(crate) fn npmrc_tag() -> Option<String> {
    for path in [
        env::current_dir().ok()?.join(".npmrc"),
        PathBuf::from(env::var("HOME").ok()?).join(".npmrc"),
    ] {
        if let Ok(text) = fs::read_to_string(path) {
            for line in text.lines().rev() {
                if let Some(v) = line
                    .trim()
                    .strip_prefix("tag")
                    .and_then(|s| s.trim_start().strip_prefix('='))
                {
                    let v = v
                        .split('#')
                        .next()
                        .unwrap_or("")
                        .trim()
                        .trim_matches(['"', '\''])
                        .to_owned();
                    if !v.is_empty() {
                        return Some(v);
                    }
                }
            }
        }
    }
    None
}
