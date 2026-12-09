//! Hosted bots in voice channels (ADR-0020): the `voice` capability gates `voice.join`, and a
//! bot granted it is loaded with the member secret matching its registered member key.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::bot_kit;
use crate::support;

use bot_kit::{Files, bot_id, connect_bot, dev_policy, install, manifest, package, upload};
use serde_json::json;
use support::{Net, code, community, ok};
use zaun_community_engine::bot_policy::{BotEffect, BotLoad};
use zaun_community_engine::transport::Control;
use zaun_community_engine::{AttachmentLimits, CreationPolicy, EngineConfig, VoiceConfig};
use zaun_community_protocol::b64;
use zaun_community_protocol::ids::{BotId, ChannelId};

/// View, send, connect and speak.
const VOICE_BITS: u64 = 1 | 1 << 16 | 1 << 32 | 1 << 33;

fn net() -> (Net, Files) {
    net_with(dev_policy())
}

fn net_with(policy: zaun_community_engine::bot_policy::BotPolicy) -> (Net, Files) {
    let mut net = Net::with_config(EngineConfig {
        creation: CreationPolicy::Open,
        attachments: Some(AttachmentLimits::default()),
        bots: Some(policy),
        voice: Some(VoiceConfig::default()),
        ..EngineConfig::default()
    });
    let files = Files::default();
    net.engine.set_package_files(Box::new(files.clone()));
    (net, files)
}

fn load_of(net: &Net, bot: BotId) -> BotLoad {
    net.transport
        .controls
        .iter()
        .rev()
        .find_map(|c| match c {
            Control::Bot(BotEffect::Load(l)) if l.bot_id == bot => Some((**l).clone()),
            _ => None,
        })
        .expect("a load for the bot")
}

fn join_body() -> serde_json::Value {
    json!({"key_package": b64::encode(b"a bot's key package")})
}

#[test]
fn voice_needs_the_capability_and_the_kept_key_is_the_members() {
    let (mut net, files) = net();
    let mut f = community(&mut net, "music", 0);
    let c = f.owner.community.unwrap();
    let lounge = ok(&f.owner.call(
        &mut net,
        "channel.create",
        None,
        json!({"kind": {"t": "voice"}, "name": "Lounge"}),
    ));
    let lounge: ChannelId = serde_json::from_value(lounge["channel_id"].clone()).unwrap();

    // Without `voice`: loaded without a key, and voice.join is refused.
    let quiet = manifest("org.example.quiet", "1.0.0", VOICE_BITS, json!({}));
    let quiet = package("org.example.quiet", "1.0.0", None, &quiet);
    let card = ok(&install(
        &mut net,
        &files,
        &mut f.owner,
        f.general,
        &quiet,
        json!({}),
    ));
    assert!(load_of(&net, bot_id(&card)).voice_key.is_none());
    assert_eq!(card["capabilities"]["voice"], false);
    let mut bot = connect_bot(&mut net, &card, c);
    let refused = bot.call(&mut net, "voice.join", Some(lounge), join_body());
    assert_eq!(code(&refused), "FORBIDDEN");

    // With `voice`: the load carries the member's secret, and the bot joins.
    let dj = manifest(
        "org.example.dj",
        "1.0.0",
        VOICE_BITS,
        json!({"voice": true}),
    );
    let dj = package("org.example.dj", "1.0.0", None, &dj);
    let card = ok(&install(
        &mut net,
        &files,
        &mut f.owner,
        f.general,
        &dj,
        json!({}),
    ));
    assert_eq!(card["capabilities"]["voice"], true);
    let key = load_of(&net, bot_id(&card)).voice_key.expect("a voice key");
    ok(&f
        .owner
        .call(&mut net, "voice.join", Some(lounge), join_body()));
    let mut dj_bot = connect_bot(&mut net, &card, c);
    ok(&dj_bot.call(&mut net, "voice.join", Some(lounge), join_body()));
    // The owner sees the bot join with the member key the kept secret belongs to.
    f.owner.pull(&mut net);
    let joined = f.owner.events_of("voice.joined");
    let listed = joined
        .iter()
        .find(|e| e["body"]["participant"]["member_id"] == card["member_id"])
        .expect("the bot's voice.joined");
    let public = b64::encode(key.0.public_key().as_bytes());
    assert_eq!(listed["body"]["participant"]["member_public_key"], public);
}

#[test]
fn the_operator_ceiling_can_forbid_voice() {
    let mut policy = dev_policy();
    policy.ceiling.capabilities.voice = false;
    let (mut net, files) = net_with(policy);
    let mut f = community(&mut net, "quiet", 0);
    let dj = manifest(
        "org.example.dj",
        "1.0.0",
        VOICE_BITS,
        json!({"voice": true}),
    );
    let dj = package("org.example.dj", "1.0.0", None, &dj);
    let chosen = json!({"grants": {"capabilities": {"voice": true}}});
    let asked = install(&mut net, &files, &mut f.owner, f.general, &dj, chosen);
    assert_eq!(code(&asked), "FORBIDDEN");
    // The defaults are what the manifest asks for within the ceiling: no voice.
    let card = ok(&install(
        &mut net,
        &files,
        &mut f.owner,
        f.general,
        &dj,
        json!({}),
    ));
    assert_eq!(card["capabilities"]["voice"], false);
}

/// The operator's ceiling applies to bots already installed (audit A8): after `[bots]`
/// stops allowing voice, the bot loads without its secret, its card says so, and
/// `voice.join` is refused; raising the ceiling again restores what the owner granted.
#[test]
fn a_lowered_ceiling_takes_voice_from_an_installed_bot() {
    let (mut net, files) = net();
    let mut f = community(&mut net, "lowered", 0);
    let c = f.owner.community.unwrap();
    let lounge = ok(&f.owner.call(
        &mut net,
        "channel.create",
        None,
        json!({"kind": {"t": "voice"}, "name": "Lounge"}),
    ));
    let lounge: ChannelId = serde_json::from_value(lounge["channel_id"].clone()).unwrap();
    let dj = manifest(
        "org.example.dj",
        "1.0.0",
        VOICE_BITS,
        json!({"voice": true}),
    );
    let dj = package("org.example.dj", "1.0.0", None, &dj);
    let card = ok(&install(
        &mut net,
        &files,
        &mut f.owner,
        f.general,
        &dj,
        json!({}),
    ));
    let bot = bot_id(&card);

    let mut lowered = net.config.clone();
    lowered.bots.as_mut().unwrap().ceiling.capabilities.voice = false;
    let raised = std::mem::replace(&mut net.config, lowered);
    net.restart();
    f.owner.hello(&mut net, Some(c));
    let load = net
        .engine
        .hosted_bots()
        .into_iter()
        .find(|l| l.bot_id == bot)
        .expect("the bot still starts");
    assert!(!load.grants.capabilities.voice);
    assert!(load.voice_key.is_none());
    let seen = ok(&f
        .owner
        .call(&mut net, "bot.get", None, json!({"bot_id": card["bot_id"]})));
    assert_eq!(seen["capabilities"]["voice"], false);
    let mut dj_bot = connect_bot(&mut net, &card, c);
    let refused = dj_bot.call(&mut net, "voice.join", Some(lounge), join_body());
    assert_eq!(code(&refused), "FORBIDDEN");

    net.config = raised;
    net.restart();
    let load = net
        .engine
        .hosted_bots()
        .into_iter()
        .find(|l| l.bot_id == bot)
        .unwrap();
    assert!(load.voice_key.is_some());
}

#[test]
fn updates_grants_and_state_changes_keep_the_member_secret() {
    let (mut net, files) = net();
    let mut f = community(&mut net, "kept", 0);
    let app = "org.example.dj";
    let caps = json!({"voice": true});
    let v1 = package(
        app,
        "1.0.0",
        None,
        &manifest(app, "1.0.0", VOICE_BITS, caps.clone()),
    );
    let card = ok(&install(
        &mut net,
        &files,
        &mut f.owner,
        f.general,
        &v1,
        json!({}),
    ));
    let bot = bot_id(&card);
    let key = load_of(&net, bot).voice_key.expect("a voice key");

    let v2 = package(
        app,
        "1.1.0",
        None,
        &manifest(app, "1.1.0", VOICE_BITS, caps),
    );
    let id = upload(&mut net, &files, &mut f.owner, f.general, &v2);
    let body = |extra: serde_json::Value| {
        let mut b = json!({"bot_id": card["bot_id"]});
        b.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        b
    };
    for (kind, extra) in [
        ("bot.update", json!({"package": id})),
        ("bot.grant", json!({"capabilities": {"voice": true}})),
        ("bot.disable", json!({})),
        ("bot.enable", json!({})),
    ] {
        net.transport.controls.clear();
        ok(&f.owner.call(&mut net, kind, None, body(extra)));
        // Every (re)load after the change still carries the member's secret.
        for c in &net.transport.controls {
            if let Control::Bot(BotEffect::Load(l)) = c {
                let kept = l
                    .voice_key
                    .as_ref()
                    .unwrap_or_else(|| panic!("{kind}: no key"));
                assert_eq!(kept.0.public_key(), key.0.public_key(), "{kind}");
            }
        }
    }
    // Enabling loads the bot again.
    let again = load_of(&net, bot).voice_key.expect("still a voice key");
    assert_eq!(again.0.public_key(), key.0.public_key());
}

/// The owner and a hosted bot granted `voice` in one voice channel; the bot joined asking to
/// listen. Returns the net, the fixture, the bot's card and client, and the channel.
fn bot_in_voice() -> (
    Net,
    support::Fixture,
    serde_json::Value,
    support::Client,
    ChannelId,
) {
    let (mut net, files) = net();
    let mut f = community(&mut net, "music", 0);
    let c = f.owner.community.unwrap();
    let lounge = ok(&f.owner.call(
        &mut net,
        "channel.create",
        None,
        json!({"kind": {"t": "voice"}, "name": "Lounge"}),
    ));
    let lounge: ChannelId = serde_json::from_value(lounge["channel_id"].clone()).unwrap();
    let dj = manifest(
        "org.example.dj",
        "1.0.0",
        VOICE_BITS,
        json!({"voice": true}),
    );
    let dj = package("org.example.dj", "1.0.0", None, &dj);
    let card = ok(&install(
        &mut net,
        &files,
        &mut f.owner,
        f.general,
        &dj,
        json!({}),
    ));
    ok(&f
        .owner
        .call(&mut net, "voice.join", Some(lounge), join_body()));
    let mut bot = connect_bot(&mut net, &card, c);
    let mut body = join_body();
    body["self_deaf"] = json!(false);
    let joined = ok(&bot.call(&mut net, "voice.join", Some(lounge), body));
    let me = joined["participants"].as_array().unwrap().last().unwrap();
    assert_eq!(me["member_id"], card["member_id"]);
    assert_eq!(me["self_deaf"], true, "a hosted bot is always deafened");
    (net, f, card, bot, lounge)
}

#[test]
fn a_hosted_bot_is_always_deafened_so_members_wrap_it_no_keys() {
    let (mut net, mut f, card, mut bot, _) = bot_in_voice();
    f.owner.pull(&mut net);
    let joined = f.owner.events_of("voice.joined");
    let listed = joined
        .iter()
        .find(|e| e["body"]["participant"]["member_id"] == card["member_id"])
        .expect("the bot's voice.joined");
    assert_eq!(listed["body"]["participant"]["self_deaf"], true);
    // It may mute itself, never undeafen.
    let undeafen = bot.call(&mut net, "voice.update", None, json!({"self_deaf": false}));
    assert_eq!(code(&undeafen), "BAD_REQUEST");
    ok(&bot.call(&mut net, "voice.update", None, json!({"self_mute": true})));
}

#[test]
fn losing_the_voice_grant_ends_the_bots_stay() {
    let (mut net, mut f, card, _bot, _) = bot_in_voice();
    f.owner.pull(&mut net);
    f.owner.events.clear();
    ok(&f.owner.call(
        &mut net,
        "bot.grant",
        None,
        json!({"bot_id": card["bot_id"], "capabilities": {"voice": false}}),
    ));
    f.owner.pull(&mut net);
    let left = f.owner.events_of("voice.left");
    let bot_left = left
        .iter()
        .find(|e| e["body"]["member_id"] == card["member_id"])
        .expect("the bot's stay ended");
    assert_eq!(bot_left["body"]["reason"], "access");
}
