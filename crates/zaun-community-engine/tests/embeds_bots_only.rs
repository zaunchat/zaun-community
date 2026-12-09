//! Embeds are for bots only, as components are (specification §8.5), but for one link
//! preview (`link_previews.rs`): a person's `message.send` or `message.edit` with any other
//! embed is `BAD_REQUEST{field:"embeds"}`, before any permission check, while a bot's goes
//! through; removing embeds and links in content are unchanged.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;

use serde_json::{Value, json};
use support::{Client, Net, code, community, mark_external_bot, ok};
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::ids::{ChannelId, RoleId};

fn embeds_refused(resp: &Value) {
    assert_eq!(code(resp), "BAD_REQUEST", "{resp}");
    assert_eq!(resp["error"]["field"], "embeds", "{resp}");
}

fn send(who: &mut Client, net: &mut Net, ch: ChannelId, body: Value) -> Value {
    who.call(net, "message.send", Some(ch), body)
}

fn edit(who: &mut Client, net: &mut Net, ch: ChannelId, id: &Value, body: Value) -> Value {
    let mut body = body;
    body["message_id"] = id.clone();
    who.call(net, "message.edit", Some(ch), body)
}

fn deny_embed_links(net: &mut Net, owner: &mut Client, ch: ChannelId) {
    let deny = json!({"set": [{"target": {"t": "role", "c": RoleId::EVERYONE},
        "allow": "0", "deny": P::EMBED_LINKS.bits().to_string()}], "remove": []});
    ok(&owner.call(net, "channel.permissions.update", Some(ch), deny));
}

#[test]
fn a_person_cannot_send_embeds_even_with_embed_links() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Persons", 1);
    let ch = f.general;
    let embed = json!({"content": "hi", "embeds": [{"title": "t"}]});
    // The owner holds every bit, the member `EMBED_LINKS` from `@everyone`.
    embeds_refused(&send(&mut f.owner, &mut net, ch, embed.clone()));
    embeds_refused(&send(&mut f.members[0], &mut net, ch, embed.clone()));
    // Without `EMBED_LINKS` it is still the bot-only refusal, never `FORBIDDEN{missing}`.
    deny_embed_links(&mut net, &mut f.owner, ch);
    embeds_refused(&send(&mut f.members[0], &mut net, ch, embed));
    // Nothing was stored.
    let page = ok(&f
        .owner
        .call(&mut net, "message.history", Some(ch), json!({"limit": 100})));
    assert_eq!(page["messages"], json!([]), "{page}");
}

#[test]
fn a_person_cannot_add_embeds_in_an_edit_but_may_send_an_empty_list() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Edits", 1);
    let ch = f.general;
    let add = json!({"content": "hi", "embeds": [{"title": "t"}]});
    for who in [&mut f.owner, &mut f.members[0]] {
        let id = ok(&send(who, &mut net, ch, json!({"content": "hi"})))["message_id"].clone();
        embeds_refused(&edit(who, &mut net, ch, &id, add.clone()));
        ok(&edit(
            who,
            &mut net,
            ch,
            &id,
            json!({"content": "x", "embeds": []}),
        ));
    }
    deny_embed_links(&mut net, &mut f.owner, ch);
    let member = &mut f.members[0];
    let id = ok(&send(member, &mut net, ch, json!({"content": "hi"})))["message_id"].clone();
    embeds_refused(&edit(member, &mut net, ch, &id, add));
}

#[test]
fn a_bot_sends_edits_and_removes_embeds() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Bots", 1);
    let ch = f.general;
    mark_external_bot(&net, f.genesis.community_id, f.members[0].member.unwrap());
    let bot = &mut f.members[0];
    let sent = send(
        bot,
        &mut net,
        ch,
        json!({"content": "", "embeds": [{"title": "a"}]}),
    );
    let id = ok(&sent)["message_id"].clone();
    let new = json!({"content": "", "embeds": [{"title": "b"}]});
    ok(&edit(bot, &mut net, ch, &id, new));
    ok(&edit(
        bot,
        &mut net,
        ch,
        &id,
        json!({"content": "text", "embeds": []}),
    ));
    let page = ok(&f
        .owner
        .call(&mut net, "message.history", Some(ch), json!({"limit": 100})));
    let m = &page["messages"][0];
    assert_eq!(m["content"], "text", "{page}");
    assert!(m.get("embeds").is_none(), "{m}");
}

#[test]
fn links_in_a_persons_content_still_need_embed_links() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Links", 1);
    let ch = f.general;
    let link = json!({"content": "see https://example.org"});
    ok(&send(&mut f.members[0], &mut net, ch, link.clone()));
    deny_embed_links(&mut net, &mut f.owner, ch);
    let refused = send(&mut f.members[0], &mut net, ch, link);
    assert_eq!(code(&refused), "FORBIDDEN", "{refused}");
    assert_eq!(
        refused["error"]["missing"],
        P::EMBED_LINKS.bits().to_string()
    );
}
