//! Host bindings generated from the `zaun:bot` WIT world in `wit/`, vendored unchanged from
//! the `zaun-bot` repository (the source of truth; see `wit/VENDORED`).

wasmtime::component::bindgen!({ path: "wit", world: "bot" });
