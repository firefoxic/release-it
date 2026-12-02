use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReleaseType {
    Stable,
    Unnamed,
    Named,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Bump {
    Major,
    Minor,
    Patch,
}

#[derive(Debug)]
pub(crate) struct Package {
    pub(crate) dir: PathBuf,
    pub(crate) name: String,
    pub(crate) notes: String,
    pub(crate) bump: Bump,
    pub(crate) current: String,
    pub(crate) version: String,
    pub(crate) tag: String,
}

pub(crate) struct App {
    pub(crate) root: PathBuf,
    pub(crate) branch: String,
    pub(crate) kind: ReleaseType,
    pub(crate) suffix: String,
    pub(crate) first_major: bool,
    pub(crate) dry: bool,
    pub(crate) mono: bool,
    pub(crate) packages: Vec<Package>,
}
