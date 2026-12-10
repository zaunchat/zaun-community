//! Every integration test of this crate, in one test binary: each file under `tests/` is a
//! module here (one binary links once, where a binary per file linked the crate graph each
//! time). A new test file needs its `mod` line below; `every_test_file_is_a_module` checks.
//! Shared helpers are modules here too (`use crate::support;` in a test file).
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod bot_package;
mod client_ack;
mod client_backoff;
mod client_binding;
mod client_catch_up;
mod client_cursors;
mod client_dialled;
mod client_fixture;
mod client_framing;
mod client_host;
mod client_host_restart;
mod client_incarnation;
mod client_keepalive;
mod client_live_only;
mod client_member;
mod client_owner;
mod client_pair_held;
mod client_pipelined;
mod client_prepared;
mod client_reconnect;
mod client_removed;
mod client_resume;
mod client_retry;
mod client_rotation;
mod client_secrets;
mod client_viewing;
mod client_welcome;
mod command_bodies;
mod command_bot_source;
mod command_bots;
mod command_embeds;
mod command_golden;
mod command_governance;
mod command_limits;
mod command_malformed;
mod command_permissions;
mod command_ranges;
mod command_responses;
mod command_rules;
mod command_rules_admission;
mod command_search;
mod command_secrets;
mod command_spec_names;
mod envelope_errors;
mod envelope_event;
mod envelope_golden;
mod envelope_idempotency;
mod envelope_limits;
mod envelope_malformed;
mod envelope_secrets;
mod event_parse;
mod fixups_batch;
mod fixups_errors;
mod fixups_event_serialize;
mod fixups_limits;
mod fixups_rotation_json;
mod fixups_unbound;
mod framing_app_data;
mod framing_encode;
mod framing_proptest;
mod framing_reassembly;
mod page_budgets;
mod permissions_admission;
mod permissions_denial;
mod permissions_dm;
mod permissions_fixture;
mod permissions_gate;
mod permissions_governance;
mod permissions_keep_files;
mod permissions_lockdown;
mod permissions_manage_bots;
mod permissions_members;
mod permissions_overrides;
mod permissions_props_manage;
mod permissions_props_resolve;
mod permissions_resolve;
mod permissions_restrict;
mod permissions_roles;
mod permissions_safety;
mod permissions_table;
mod permissions_table_rows;
mod permissions_world;
mod rfc10073;
mod signed_fixtures;
mod signed_golden;
mod signed_malformed;
mod signed_migration;
mod signed_prerotation;
mod signed_proofs;
mod signed_rotation;
mod signed_rules;
mod signed_validity;
mod typing_privacy;

/// Cargo finds no test file by itself (`autotests = false`): each must be a module above.
#[test]
fn every_test_file_is_a_module() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let main = std::fs::read_to_string(dir.join("main.rs")).unwrap();
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if path.extension().is_some_and(|e| e == "rs") && stem != "main" {
            assert!(
                main.contains(&format!("\nmod {stem};\n")),
                "tests/{stem}.rs is not in tests/main.rs"
            );
        }
    }
}
