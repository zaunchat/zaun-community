use super::*;

fn caps(network: &[&str]) -> Capabilities {
    Capabilities {
        message_content: true,
        members: true,
        presence: false,
        timers: true,
        attachments: false,
        voice: false,
        dms: false,
        storage_bytes: 10,
        network: network.iter().map(|s| (*s).to_owned()).collect(),
        local_network: Vec::new(),
    }
}

#[test]
fn host_patterns() {
    let cases = [
        ("api.example.org", "api.example.org", true),
        ("api.example.org", "API.Example.org.", true),
        ("api.example.org", "x.api.example.org", false),
        ("*.example.org", "api.example.org", true),
        ("*.example.org", "a.b.example.org", true),
        ("*.example.org", "example.org", false),
        ("*.example.org", "badexample.org", false),
        ("*", "anything.test", true),
        ("*", "", false),
        ("example.org", "", false),
    ];
    for (pattern, host, want) in cases {
        assert_eq!(host_matches(pattern, host), want, "{pattern} vs {host}");
    }
}

#[test]
fn network_intersection_keeps_only_covered_patterns() {
    let request = caps(&[
        "api.example.org",
        "*.cdn.example.org",
        "evil.test",
        "*.example.org",
    ]);
    let ceiling = caps(&["*.example.org"]);
    let got = request.intersect(&ceiling);
    assert_eq!(
        got.network,
        ["api.example.org", "*.cdn.example.org", "*.example.org"]
    );
    let exact_ceiling = caps(&["api.example.org"]);
    assert_eq!(
        request.intersect(&exact_ceiling).network,
        ["api.example.org"]
    );
    let any = caps(&["*"]);
    assert_eq!(request.intersect(&any).network, request.network);
    assert!(
        caps(&["*"])
            .intersect(&caps(&["a.test"]))
            .network
            .is_empty()
    );
}

#[test]
fn effective_grants_are_the_three_way_intersection() {
    let manifest = Grants {
        permissions: 0b1111,
        capabilities: caps(&["a.test", "b.test"]),
    };
    let installer = Grants {
        permissions: 0b0111,
        capabilities: Capabilities {
            storage_bytes: 5,
            ..caps(&["a.test", "b.test"])
        },
    };
    let ceiling = Grants {
        permissions: 0b1101,
        capabilities: Capabilities {
            message_content: false,
            ..caps(&["*"])
        },
    };
    let got = Grants::effective(&manifest, &installer, &ceiling);
    assert_eq!(got.permissions, 0b0101);
    assert!(!got.capabilities.message_content);
    assert_eq!(got.capabilities.storage_bytes, 5);
    assert_eq!(got.capabilities.network, ["a.test", "b.test"]);
    assert!(got.within(&manifest));
    assert!(!manifest.within(&got));
}

#[test]
fn allows_host_uses_the_patterns() {
    let c = caps(&["*.example.org"]);
    assert!(c.allows_host("api.example.org"));
    assert!(!c.allows_host("example.org"));
    assert!(!Capabilities::default().allows_host("api.example.org"));
}
