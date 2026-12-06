//! What `import --dry-run` prints.

use zaun_community_engine::export::ImportPreview;

use crate::cli::say::say;

/// `import --dry-run`: what the bundle would bring in. Prints ids, names and grants; never
/// message content or secrets.
pub(super) fn print_preview(p: &ImportPreview) {
    let s = &p.summary;
    say!("dry run: the bundle verifies; nothing was imported");
    say!(
        "community {} (descriptor revision {}, delegation epoch {})",
        s.community_id.to_b64(),
        s.revision,
        s.epoch
    );
    say!(
        "  {} members, {} messages, {} attachment files",
        s.members,
        s.messages,
        s.attachments
    );
    say!("  who can run it:");
    for a in &p.admins {
        let role = if a.owner { "owner" } else { "ADMINISTRATOR" };
        let name = a.nickname.as_deref().unwrap_or("-");
        say!("    {} {name:?} ({role})", a.member_id.to_b64());
    }
    if p.everyone_admin {
        say!("    WARNING: @everyone holds ADMINISTRATOR: every member can run it");
    }
    if p.bots.is_empty() {
        say!("  bots: none");
    }
    for b in &p.bots {
        say!(
            "  bot {} {} {:?} ({}, {}, {})",
            b.app_id,
            b.version,
            b.name,
            b.bot_id.to_b64(),
            b.state,
            if b.signed { "signed" } else { "UNSIGNED" }
        );
        let names: Vec<&str> = b.permissions.iter_names().map(|(n, _)| n).collect();
        let names = if names.is_empty() {
            "none".to_owned()
        } else {
            names.join(", ")
        };
        say!("    permissions: {names}");
        say!("    grants: {}", b.grants);
    }
}
