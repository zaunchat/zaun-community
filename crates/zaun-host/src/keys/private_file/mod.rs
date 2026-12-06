//! Secret files: created with mode 0600 (never chmod-ed afterwards), refused when readable by
//! group or others, read into zeroizing buffers.

mod checks;
mod create;
mod error;
mod read;

pub use checks::{check_owner, check_private, check_private_dir};
pub use create::create;
pub use error::PrivateFileError;
pub use read::{read, read_owned};
