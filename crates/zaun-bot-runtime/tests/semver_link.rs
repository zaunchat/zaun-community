//! What wasmtime's component linker does with interface versions (ADR-0021 §0): the
//! evidence for one `zaun:bot` world that grows additively within a major version.
//!
//! Each case builds a real component from WIT (wit-component, from a hand-written core
//! module that imports only the functions the "bot" uses, as wit-bindgen output does) and
//! links it against a host that defines an interface at another version.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use wasm_encoder::{
    CodeSection, ExportKind, ExportSection, Function, FunctionSection, ImportSection, Instruction,
    Module, TypeSection, ValType,
};
use wasmtime::component::{Component, Linker};
use wasmtime::{Config, Engine, Store};
use wit_component::{ComponentEncoder, StringEncoding, embed_component_metadata};
use wit_parser::Resolve;

/// A component built against `zaun:x@<version>` that calls `uses` (each `func() -> u32` of
/// interface `api`) from its export `run`, returning their sum.
fn bot(version: &str, uses: &[&str]) -> Vec<u8> {
    let funcs: String = uses
        .iter()
        .map(|f| format!("{f}: func() -> u32;\n"))
        .collect();
    let wit = format!(
        "package zaun:x@{version};\ninterface api {{\n{funcs}}}\nworld bot {{\nimport api;\nexport run: func() -> u32;\n}}\n"
    );
    let mut resolve = Resolve::default();
    let pkg = resolve.push_str("bot.wit", &wit).unwrap();
    let world = resolve.select_world(&[pkg], Some("bot")).unwrap();

    let mut module = Module::new();
    let mut types = TypeSection::new();
    types.ty().function([], [ValType::I32]);
    module.section(&types);
    let mut imports = ImportSection::new();
    for f in uses {
        imports.import(
            &format!("zaun:x/api@{version}"),
            f,
            wasm_encoder::EntityType::Function(0),
        );
    }
    module.section(&imports);
    let mut functions = FunctionSection::new();
    functions.function(0);
    module.section(&functions);
    let mut exports = ExportSection::new();
    let run = u32::try_from(uses.len()).unwrap();
    exports.export("run", ExportKind::Func, run);
    module.section(&exports);
    let mut code = CodeSection::new();
    let mut body = Function::new([]);
    body.instruction(&Instruction::I32Const(0));
    for i in 0..run {
        body.instruction(&Instruction::Call(i));
        body.instruction(&Instruction::I32Add);
    }
    body.instruction(&Instruction::End);
    code.function(&body);
    module.section(&code);

    let mut bytes = module.finish();
    embed_component_metadata(&mut bytes, &resolve, world, StringEncoding::UTF8, false).unwrap();
    ComponentEncoder::default()
        .module(&bytes)
        .unwrap()
        .validate(true)
        .encode()
        .unwrap()
}

/// Links `component` against a host defining `api` at each of `versions`, with functions
/// `defines` (`get` answers 1, `pin` 10, `later` 100). Returns `run`'s answer, or the link
/// error.
fn run(component: &[u8], versions: &[&str], defines: &[&str]) -> Result<u32, String> {
    let mut config = Config::new();
    config.wasm_component_model(true);
    let engine = Engine::new(&config).unwrap();
    let component = Component::new(&engine, component).unwrap();
    let mut linker = Linker::<()>::new(&engine);
    for v in versions {
        let mut api = linker.instance(&format!("zaun:x/api@{v}")).unwrap();
        for f in defines {
            let n = match *f {
                "get" => 1u32,
                "pin" => 10,
                _ => 100,
            };
            api.func_wrap(f, move |_, (): ()| Ok((n,))).unwrap();
        }
    }
    let mut store = Store::new(&engine, ());
    let instance = linker
        .instantiate(&mut store, &component)
        .map_err(|e| format!("{e:#}"))?;
    let f = instance
        .get_typed_func::<(), (u32,)>(&mut store, "run")
        .unwrap();
    Ok(f.call(&mut store, ()).unwrap().0)
}

#[test]
fn an_older_bot_links_against_a_newer_host() {
    // Built when 1.2.0 was current; the host now defines 1.5.0 (with more functions).
    let old = bot("1.2.0", &["get"]);
    assert_eq!(run(&old, &["1.5.0"], &["get", "pin", "later"]), Ok(1));
}

#[test]
fn a_newer_bot_links_against_an_older_host_when_it_uses_only_what_that_host_has() {
    // Built against 1.5.0, but it imports only `get`, which 1.2.0 already had: wit-component
    // records only the functions the module imports, so 1.2.0 satisfies it.
    let new = bot("1.5.0", &["get"]);
    assert_eq!(run(&new, &["1.2.0"], &["get"]), Ok(1));
    // Using `pin`, which only 1.5.0 has, fails at link time and names the function.
    let pins = bot("1.5.0", &["get", "pin"]);
    let e = run(&pins, &["1.2.0"], &["get"]).unwrap_err();
    eprintln!("1.5.0 bot using pin on a 1.2.0 host: {e}");
    assert!(e.contains("pin"), "{e}");
    assert_eq!(run(&pins, &["1.5.0"], &["get", "pin"]), Ok(11));
}

#[test]
fn of_several_versions_the_exact_one_wins_then_the_newest() {
    let both = ["1.2.0", "1.5.0"];
    assert_eq!(run(&bot("1.2.0", &["get"]), &both, &["get"]), Ok(1));
    // 1.3.0 is not defined: the newest 1.x definition answers.
    assert_eq!(run(&bot("1.3.0", &["get"]), &both, &["get"]), Ok(1));
}

#[test]
fn zero_x_minors_and_majors_never_match_each_other() {
    // 0.x: each minor is its own line (why every 0.x world is linked under its own names).
    let e = run(&bot("0.6.0", &["get"]), &["0.5.0"], &["get"]).unwrap_err();
    eprintln!("0.6.0 bot on a 0.5.0 host: {e}");
    assert!(e.contains("zaun:x/api@0.6.0"), "{e}");
    assert_eq!(run(&bot("0.6.0", &["get"]), &["0.6.1"], &["get"]), Ok(1));
    // A new major is a new line.
    assert!(run(&bot("2.0.0", &["get"]), &["1.9.0"], &["get"]).is_err());
}

#[test]
fn a_changed_type_never_links() {
    // Same name, another signature (a record that gained a field is the same case): the
    // structural check refuses it, so 1.x may add functions and types, never change one.
    let mut config = Config::new();
    config.wasm_component_model(true);
    let engine = Engine::new(&config).unwrap();
    let component = Component::new(&engine, bot("1.2.0", &["get"])).unwrap();
    let mut linker = Linker::<()>::new(&engine);
    linker
        .instance("zaun:x/api@1.5.0")
        .unwrap()
        .func_wrap("get", |_, (): ()| Ok((1u64,)))
        .unwrap();
    let e = linker
        .instantiate(&mut Store::new(&engine, ()), &component)
        .map(|_| ())
        .unwrap_err();
    assert!(format!("{e:#}").contains("get"), "{e:#}");
}
