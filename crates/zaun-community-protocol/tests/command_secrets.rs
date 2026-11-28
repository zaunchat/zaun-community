//! An `InviteSecret` never appears in `Debug` output of a command, a response or an error
//! (specification §8.6: secrets MUST NOT be logged).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::json;
use zaun_community_protocol::b64;
use zaun_community_protocol::command::object::InviteLink;
use zaun_community_protocol::command::{Command, invite};
use zaun_community_protocol::ids::InviteSecret;
use zaun_community_protocol::keys::PUBLIC_KEY_LEN;

fn key() -> String {
    let mut bytes = vec![0u8; PUBLIC_KEY_LEN];
    bytes[0] = 1;
    b64::encode(&bytes)
}

fn secret() -> InviteSecret {
    InviteSecret::from_bytes(*b"sEcReT-sEcReT-sEcReT-sEcReT-1234")
}

/// Fragments of the secret that must not show up: its base64url and its raw bytes as text.
fn leaks(text: &str, secret: &InviteSecret) -> bool {
    let encoded = secret.expose_b64();
    text.contains(&encoded)
        || text.contains(&encoded[..16])
        || text.contains("sEcReT")
        || text.contains(&format!("{:?}", secret.expose()))
}

fn redeem_body(secret_text: &str) -> String {
    json!({
        "invite_secret": secret_text,
        "member_public_key": key(),
        "registration": {"bytes": "AQI", "sig": "AwQ"},
        "profile": {"display_name": "Ada"},
    })
    .to_string()
}

#[test]
fn redeem_command_debug_is_redacted() {
    let secret = secret();
    let command = Command::parse("invite.redeem", &redeem_body(&secret.expose_b64())).unwrap();
    let Command::InviteRedeem(body) = &command else {
        panic!("wrong variant")
    };
    assert_eq!(body.invite_secret, secret);
    for shown in [
        format!("{command:?}"),
        format!("{command:#?}"),
        format!("{body:?}"),
    ] {
        assert!(!leaks(&shown, &secret), "{shown}");
        assert!(shown.contains("InviteSecret(<redacted>)"));
    }
}

#[test]
fn errors_about_a_redeem_body_do_not_echo_the_secret() {
    let secret = secret();
    let good = secret.expose_b64();
    // A later field is malformed, the secret is one byte too long, or not canonical.
    let mut bad_key = redeem_body(&good);
    bad_key = bad_key.replace(&key(), "AA");
    let cases = [
        bad_key,
        redeem_body(&format!("{good}AA")),
        redeem_body(&format!("{good}=")),
        redeem_body(&good).replace("Ada", ""),
    ];
    for body in cases {
        let err = Command::parse("invite.redeem", &body).unwrap_err();
        for shown in [format!("{err:?}"), err.to_string()] {
            assert!(!leaks(&shown, &secret), "{shown}");
        }
    }
}

#[test]
fn invite_link_is_redacted_in_responses() {
    let secret = secret();
    let link = format!("zaun://join/{}", secret.expose_b64());
    let created = invite::Created {
        invite_id: zaun_community_protocol::ids::InviteId::from_bytes([7; 16]),
        link: InviteLink::new(link.clone()),
        expires_at: None,
        max_uses: 0,
    };
    let shown = format!("{created:?}");
    assert!(
        !leaks(&shown, &secret) && !shown.contains("zaun://"),
        "{shown}"
    );
    let json = serde_json::to_string(&created).unwrap();
    assert!(json.contains(&link), "the wire form still carries the link");
    let back: invite::Created = serde_json::from_str(&json).unwrap();
    assert_eq!(back.link.expose(), link);
    assert!(!format!("{back:?}").contains("zaun://"));
}
