//! Every integration test of this crate, in one test binary: each file under `tests/` is a
//! module here (one binary links once, where a binary per file linked the crate graph each
//! time). A new test file needs its `mod` line below; `every_test_file_is_a_module` checks.
//! Shared helpers are modules here too (`use crate::support;` in a test file).
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod admin_common;
mod automod_kit;
mod bot_kit;
mod common;
mod expression_kit;
mod ix_support;
mod lockdown_util;
mod membership_kit;
mod relay_common;
mod review_kit;
mod search_kit;
mod support;

mod abuse_kit;
mod ack_memory;
mod actor_scope;
mod admin_chan_order;
mod admin_chan_update;
mod admin_expiry;
mod admin_handoff;
mod admin_icon;
mod admin_overrides;
mod admin_profile;
mod admin_publish;
mod admin_rotation;
mod admin_visibility;
mod attachments;
mod audience_among;
mod audit_db;
mod audit_host;
mod audit_list;
mod audit_secrets;
mod audit_visibility;
mod automod_export;
mod automod_messages;
mod automod_profile;
mod automod_review;
mod automod_rules;
mod avatars;
mod bot11_audit_target;
mod bot11_members;
mod bot11_message_get;
mod bot11_permissions;
mod bot11_reactions;
mod bot11_strip;
mod bot12_event_members;
mod bot_logs;
mod bots_at_rest;
mod bots_ceiling;
mod bots_config;
mod bots_lifecycle;
mod bots_manage;
mod bots_managers;
mod bots_moderation;
mod bots_pending;
mod bots_source;
mod bots_transparency;
mod bots_voice;
mod command_permissions;
mod command_permissions_export;
mod conn_table;
mod delivery_caps;
mod dms;
mod embeds;
mod embeds_bots_only;
mod expression_e2e;
mod expression_export;
mod expression_images;
mod expression_use;
mod expressions;
mod fanout_batched;
mod flow_queue;
mod flow_work;
mod governance_admission;
mod governance_grants;
mod governance_grants_flow;
mod governance_moderation;
mod governance_rates;
mod history_access;
mod idempotency_order;
mod idempotency_storage;
mod incarnation;
mod integrity;
mod interactions_auto_defer;
mod interactions_commands;
mod interactions_replies;
mod interactions_voice;
mod invite_admission;
mod invite_uses_paging;
mod keep_bots;
mod keep_files;
mod link_previews;
mod list_budgets;
mod lockdown_access;
mod lockdown_effects;
mod lockdown_expensive;
mod media_hints;
mod members_ban;
mod members_forget;
mod members_grant;
mod members_hierarchy;
mod members_kick;
mod members_lazy;
mod membership_decide;
mod membership_denials;
mod membership_policy;
mod membership_request;
mod membership_timers;
mod mentions;
mod mentions_bots;
mod mentions_edit;
mod mentions_edit_rules;
mod mentions_roles;
mod message_redaction;
mod migration;
mod migration_0015;
mod migration_0023;
mod migration_0025;
mod migration_to_latest;
mod open;
mod pair_held;
mod pins;
mod pins_migration;
mod pq_hold;
mod presence_bots;
mod presence_status;
mod presence_window;
mod purge;
mod ratelimit_abuse;
mod ratelimit_admission;
mod ratelimit_bots;
mod ratelimit_categories;
mod ratelimit_floods;
mod ratelimit_layers;
mod ratelimit_legit;
mod ratelimit_spam;
mod ratelimit_uploads;
mod reactions_channel_agreement;
mod reactions_commands;
mod reactions_moderation;
mod reauth_stale;
mod relay_files;
mod repeat_quiet;
mod reports_flow;
mod reports_limits;
mod reports_visibility;
mod retention_bots;
mod retention_sweeps;
mod review_edits;
mod review_failure;
mod review_idempotency;
mod review_limits;
mod review_order;
mod review_stickers;
mod review_verdicts;
mod review_visibility;
mod roles_order;
mod scenario_commands;
mod scenario_flow;
mod scenario_lifecycle;
mod scenario_messaging;
mod scenario_prompt_acks;
mod scenario_restart;
mod scenario_session;
mod scenario_sync;
mod schema_shape;
mod search_access;
mod search_bots;
mod search_filters;
mod search_query;
mod search_redaction;
mod signals_live;
mod size_budgets;
mod sticker_tag_optional;
mod sync_resume_paging;
mod tenancy;
mod tiered_push;
mod tiered_push_bots;
mod typing_lists;
mod typing_privacy;
mod unbound_costs;
mod voice;
mod voice_keys_request;
mod voice_video;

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
