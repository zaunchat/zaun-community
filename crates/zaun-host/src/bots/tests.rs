#[test]
fn the_engine_installs_exactly_the_worlds_the_runtime_runs() {
    assert_eq!(
        zaun_community_protocol::signed::SUPPORTED_WORLDS,
        zaun_bot_runtime::SUPPORTED_WORLDS
    );
}
