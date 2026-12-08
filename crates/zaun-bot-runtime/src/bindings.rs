//! Host bindings generated from the `zaun:bot@0.6.0` world in `wit/0.6.0/`, vendored from
//! the `zaun-bot` repository (the source of truth; see `wit/VENDORED`). Bots built against
//! 0.1.0, 0.2.0, 0.3.0, 0.4.0 and 0.5.0 are linked to the same implementation (the private
//! `v1`, `v2`, `v3`, `v4` and `v5` modules).

wasmtime::component::bindgen!({ path: "wit/0.6.0", world: "bot" });
