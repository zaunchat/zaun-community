//! Whether this process may run compiled bot code at all. Cranelift writes the code it
//! compiles and then maps it executable; a process under a write-xor-execute policy
//! (systemd's `MemoryDenyWriteExecute=yes`, or `PR_SET_MDWE`) is refused that mapping, and
//! every bot would fail as it loads. The host asks once, before it turns bots on.

use wasmtime::{Config, Engine, Module};

/// A core module with one empty exported function: compiling it maps code executable.
const PROBE: &[u8] = &[
    0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, // magic, version 1
    0x01, 0x04, 0x01, 0x60, 0x00, 0x00, // types: one `func () -> ()`
    0x03, 0x02, 0x01, 0x00, // functions: one of type 0
    0x07, 0x05, 0x01, 0x01, 0x66, 0x00, 0x00, // exports: "f" = function 0
    0x0a, 0x04, 0x01, 0x02, 0x00, 0x0b, // code: one empty body
];

/// Compiles a one-function module: `Ok` when this process can map compiled code
/// executable, else the compiler's error. It costs a few milliseconds, uses no cache and
/// leaves nothing behind.
///
/// # Errors
/// The engine's or the compiler's error, as text.
pub fn executable_memory() -> Result<(), String> {
    let engine = Engine::new(&Config::new()).map_err(|e| format!("{e:#}"))?;
    Module::new(&engine, PROBE)
        .map(drop)
        .map_err(|e| format!("{e:#}"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn compiled_code_can_run_here() {
        assert_eq!(super::executable_memory(), Ok(()));
    }
}
