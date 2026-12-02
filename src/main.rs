mod auth;
mod changelog;
mod cli;
mod model;
mod packages;
mod process;
mod release;
#[cfg(test)]
mod tests;
mod version;

use std::fmt;

pub(crate) type Result<T> = std::result::Result<T, Error>;

/// A user-facing failure: a message rendered to the terminal.
///
/// A dedicated type (rather than a bare `String`) makes the error a real
/// [`std::error::Error`], so it composes with `?` across the crate and with
/// other error types through the `From` conversions below.
#[derive(Debug)]
pub(crate) struct Error(String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

impl From<String> for Error {
    fn from(message: String) -> Self {
        Self(message)
    }
}

impl From<&str> for Error {
    fn from(message: &str) -> Self {
        Self(message.to_owned())
    }
}

pub(crate) fn error<T>(message: impl Into<Error>) -> Result<T> {
    Err(message.into())
}

fn note(message: impl AsRef<str>) {
    println!("\x1b[0;36m{}\x1b[0m", message.as_ref());
}

fn main() {
    cli::run();
}
