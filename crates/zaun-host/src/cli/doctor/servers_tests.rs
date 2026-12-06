use super::*;

fn voice_check(text: &str) -> Option<(crate::cli::doctor::Level, String)> {
    let config = FileConfig::parse(&format!("data_dir = \"/d\"\n{text}")).unwrap();
    let mut report = Report::default();
    bot_voice(&config, &mut report);
    report
        .get("bots voice")
        .map(|c| (c.level, c.detail.clone()))
}

#[test]
fn bots_in_voice_without_turn_warn() {
    use crate::cli::doctor::Level;
    assert!(
        voice_check("[voice]\nenabled = false\n").is_none(),
        "voice off"
    );
    let (level, detail) = voice_check("").unwrap();
    assert_eq!(level, Level::Warn);
    assert!(detail.contains("cannot join"), "{detail}");
    let (level, detail) = voice_check("[voice]\n[bots]\nvoice_direct = true\n").unwrap();
    assert_eq!(level, Level::Warn);
    assert!(detail.contains("IP address"), "{detail}");
    let turn = "[voice]\nice_servers = [\"turn:turn.example.org:3478\"]\n\
                    ice_credentials_file = \"/d/turn\"\n";
    assert_eq!(voice_check(turn).map(|c| c.0), Some(Level::Ok));
    assert!(voice_check("[voice]\n[bots]\nallow_voice = false\n").is_none());
}
