//! §11: rejections never echo received values (secrets, ids, bodies) back on the wire.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use zaun_community_protocol::envelope::parse_command;

#[test]
fn rejections_never_echo_received_values() {
    let secret = "SECRETzQ9inviteSECRET";
    let rid = "q8c2mD3nXyQe7pLs1aB0vw";
    let cid = "A".repeat(43);
    for text in [
        format!(r#"{{"v":"{secret}","type":"x","request_id":null,"body":{{}}}}"#),
        format!(r#"{{"v":1,"type":"x","request_id":"{secret}","body":{{}}}}"#),
        format!(
            r#"{{"v":1,"type":"x","request_id":"{rid}","community_id":"{secret}","body":{{}}}}"#
        ),
        format!(r#"{{"v":1,"type":"x","request_id":"{rid}","channel_id":"{secret}","body":{{}}}}"#),
        format!(
            r#"{{"v":1,"type":"x","request_id":"{rid}","community_id":"{cid}","body":"{secret}"}}"#
        ),
        format!(r#"{{"v":1,"type":"{secret}","request_id":null,"body":{{"secret":"{secret}"}}}}"#),
        format!(r#"{{"v":1,"type":"x","request_id":"{rid}","body":{{"secret":"{secret}"}}"#),
        format!(r#"{{"v":2,"type":"x","request_id":"{rid}","body":{{"secret":"{secret}"}}}}"#),
        secret.to_owned(),
    ] {
        let rejection = parse_command(&text, Some(1)).unwrap_err();
        let wire = serde_json::to_string(&rejection.into_response()).unwrap();
        assert!(!wire.contains(secret), "{wire}");
        assert!(!wire.contains("zQ9"), "{wire}");
    }
}
