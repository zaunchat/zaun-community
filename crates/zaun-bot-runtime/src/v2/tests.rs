//! Unit tests of the 0.2.0 adapter.

#[test]
fn one_linker_serves_every_contract_version() {
    let engine = crate::engine::Shared::new(None).expect("an engine");
    crate::instance::linker(&engine.engine).expect("0.1.0, 0.2.0 and 0.3.0 side by side");
}
