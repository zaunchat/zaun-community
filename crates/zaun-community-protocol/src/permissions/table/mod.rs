//! The command table (permissions §6, specification §8): which permissions each command
//! needs. Further hierarchy checks live in the management modules.

mod community;
mod content;

use super::requirement::Requirement;

/// Every command of the table with its requirement, in specification order.
pub const TABLE: &[(&str, Requirement)] = &concat::<LEN>(community::ROWS, content::ROWS);

const LEN: usize = community::ROWS.len() + content::ROWS.len();

const fn concat<const N: usize>(
    a: &[(&'static str, Requirement)],
    b: &[(&'static str, Requirement)],
) -> [(&'static str, Requirement); N] {
    let mut out = [a[0]; N];
    let mut i = 0;
    while i < a.len() {
        out[i] = a[i];
        i += 1;
    }
    while i < N {
        out[i] = b[i - a.len()];
        i += 1;
    }
    out
}

/// The requirement of a command by wire name; `None` for a name the table does not know
/// (the engine answers `UNSUPPORTED_COMMAND`).
#[must_use]
pub fn required(command: &str) -> Option<Requirement> {
    TABLE
        .iter()
        .find(|(name, _)| *name == command)
        .map(|(_, r)| *r)
}

/// Every command name of the table.
pub fn commands() -> impl Iterator<Item = &'static str> {
    TABLE.iter().map(|(name, _)| *name)
}
