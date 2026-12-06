//! [`say!`](say): standard output that never panics on a closed pipe.

/// `println!` that ignores write errors, so `zaun-host status | head` never panics on a
/// closed pipe.
macro_rules! say {
    ($($arg:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stdout().lock(), $($arg)*);
    }};
}

pub(crate) use say;
