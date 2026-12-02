use crate::{
    Error, Result, error,
    model::{App, Package},
    note,
};
use serde_json::Value;
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

pub(crate) fn command(program: &str, args: &[&str], cwd: &Path) -> Result<Output> {
    Command::new(program)
        .args(args)
        .current_dir(cwd)
        .output()
        .map_err(|e| Error::from(format!("could not run {program}: {e}")))
}

pub(crate) fn checked(program: &str, args: &[&str], cwd: &Path) -> Result<String> {
    let out = command(program, args, cwd)?;
    if !out.status.success() {
        return error(format!(
            "{program} {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

pub(crate) fn passthrough(program: &str, args: &[&str], cwd: &Path) -> Result<()> {
    let status = Command::new(program)
        .args(args)
        .current_dir(cwd)
        .status()
        .map_err(|e| format!("could not run {program}: {e}"))?;
    if !status.success() {
        return error(format!("{program} {} failed with {status}", args.join(" ")));
    }
    Ok(())
}

pub(crate) fn run(app: &App, program: &str, args: &[String], cwd: &Path) -> Result<()> {
    if app.dry {
        note(format!("→ {} {}", program, args.join(" ")));
        return Ok(());
    }
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let out = command(program, &refs, cwd)?;
    if !out.status.success() {
        return error(format!(
            "{program} {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(())
}

pub(crate) fn json(path: &Path) -> Result<Value> {
    serde_json::from_slice(&fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?)
        .map_err(|e| Error::from(format!("{}: invalid JSON: {e}", path.display())))
}

pub(crate) fn package_field(dir: &Path, field: &str) -> Result<String> {
    let v = json(&dir.join("package.json"))?;
    v.get(field)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| {
            Error::from(format!(
                "{} has no {field}",
                dir.join("package.json").display()
            ))
        })
}

pub(crate) fn tag_prefix(app: &App, p: &Package) -> String {
    if app.mono {
        format!("{}@", p.name)
    } else {
        "v".into()
    }
}

pub(crate) fn pnpm(app: &App, p: &Package, args: &[String]) -> Result<()> {
    let mut a = vec![];
    if app.mono {
        a.extend(["-C".to_owned(), p.dir.to_string_lossy().into_owned()]);
    }
    a.extend_from_slice(args);
    if app.dry {
        note(format!("→ pnpm {}", a.join(" ")));
        return Ok(());
    }
    let refs: Vec<&str> = a.iter().map(String::as_str).collect();
    passthrough("pnpm", &refs, &app.root)
}
