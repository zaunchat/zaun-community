//! Host bindings generated from the `zaun:bot@0.2.0` world in `wit/0.2.0/`, vendored
//! unchanged from the `zaun-bot` repository (the source of truth; see `wit/VENDORED`).
//! Bots built against 0.1.0 are linked to the same implementation (the private `v1` module).

wasmtime::component::bindgen!({ path: "wit/0.2.0", world: "bot" });
