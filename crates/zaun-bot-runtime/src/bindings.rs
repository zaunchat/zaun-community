//! Host bindings generated from the `zaun:bot@1.0.0` world in `wit/1.0.0/`, vendored from
//! the `zaun-bot` repository (the source of truth; see `wit/VENDORED`). Every 1.x bot links to
//! them (ADR-0021). Bots built against 0.1.0 to 0.6.0 are linked to the same implementation
//! (the private `v1` to `v6` modules).

wasmtime::component::bindgen!({ path: "wit/1.0.0", world: "bot" });
