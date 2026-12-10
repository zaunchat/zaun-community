//! Host bindings generated from the `zaun:bot@1.1.0` world in `wit/1.1.0/`, vendored from
//! the `zaun-bot` repository (the source of truth; see `wit/VENDORED`). Every 1.x bot links to
//! them (ADR-0021): a 1.0.0 bot imports a subset of 1.1.0's functions, whose types are
//! unchanged. Bots built against 0.1.0 to 0.6.0 are linked to the same implementation (the
//! private `v1` to `v6` modules).

wasmtime::component::bindgen!({ path: "wit/1.1.0", world: "bot" });
