//! Stream cursors (§10): dedup, gap detection, events held aside until the gap is filled.

mod bodies;
mod cursor;
mod table;
mod view;

pub use cursor::Cursor;
pub(super) use cursor::Held;
pub use table::CursorTable;
pub(super) use table::{Key, Offer};
pub use view::Viewing;
