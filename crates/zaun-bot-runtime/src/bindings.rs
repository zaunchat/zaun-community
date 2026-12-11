//! Host bindings generated from the `zaun:bot@1.2.0` world `bot` in `wit/1.2.0/`, vendored
//! from the `zaun-bot` repository (the source of truth; see `wit/VENDORED`). Every 1.x bot
//! links to them (ADR-0021): a 1.0.0 or 1.1.0 bot imports a subset of 1.2.0's functions, whose
//! types are unchanged. 1.2.0's one addition, the `event-members` export of the world
//! `bot-sdk`, is looked up per instance ([`crate::event_members`]), since bots before it lack
//! it. Bots built against 0.1.0 to 0.6.0 are linked to the same implementation (the
//! private `v1` to `v6` modules).

wasmtime::component::bindgen!({ path: "wit/1.2.0", world: "bot" });
