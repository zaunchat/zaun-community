//! Unit tests of the measurement helpers and a smoke run of every scenario.

use crate::measure::stats::{Samples, kind_of};

#[test]
fn quantiles_use_nearest_rank() {
    let mut s = Samples::default();
    for ns in [5, 1, 4, 2, 3, 10, 9, 8, 7, 6] {
        s.add(ns, 1, 2);
    }
    assert_eq!(s.quantile(0.50), 5);
    assert_eq!(s.quantile(0.99), 10);
    assert_eq!(s.quantile(0.0), 1);
    assert_eq!((s.count(), s.total_ns(), s.msgs, s.bytes), (10, 55, 10, 20));
    assert_eq!(Samples::default().quantile(0.5), 0);
}

#[test]
fn command_kinds_are_recognised() {
    let text = r#"zaun:1:{"v":1,"type":"sync.ack","request_id":"x","body":{}}"#;
    assert_eq!(kind_of(text), "sync.ack");
    assert_eq!(kind_of("zaun:1:{}"), "other");
}

#[test]
fn every_scenario_runs_end_to_end() {
    for scenario in ["setup", "fanout", "catchup", "fanout-all", "all"] {
        // Two of three members online in `fanout`, so `catchup` has one member to resume.
        let table = crate::run(scenario, 3, 4, 2).unwrap();
        assert!(table.contains("| setup | members admitted"), "{table}");
        assert!(
            table.contains("| end | client anomalies (errors, give-ups) | 0 |"),
            "{table}"
        );
        if matches!(scenario, "fanout" | "catchup") {
            assert!(
                table.contains("/ expected (viewers x M) | 8 / 8 |"),
                "{table}"
            );
        }
        if scenario == "fanout-all" {
            assert!(
                table.contains("/ expected (viewers x M) | 12 / 12 |"),
                "{table}"
            );
            // One in ten views: the poster gets the posts, the other two catch up on view.
            assert!(
                table.contains("/ expected (viewers x M) | 4 / 4 |"),
                "{table}"
            );
            assert!(
                table.contains("non-viewers at the channel head after viewing it | 2 / 2 |"),
                "{table}"
            );
        }
        // The offline member also missed the one warm-up post between the two ack groups.
        if scenario == "catchup" {
            assert!(
                table.contains("applied per member: min / max | 5 / 5 |"),
                "{table}"
            );
        }
    }
    let table = crate::run("store", 3, 30, 2).unwrap();
    assert!(
        table.contains("| history | pages / messages read |"),
        "{table}"
    );
    assert!(table.contains("| restart | Engine::open"), "{table}");
    assert!(
        table.contains("| end | client anomalies (errors, give-ups) | 0 |"),
        "{table}"
    );
    let table = crate::run("messages", 3, 40, 2).unwrap();
    assert!(
        table.contains("| busy | RATE_LIMITED responses | 0 |"),
        "{table}"
    );
    assert!(
        table.contains("| busy | client gaps detected | 0 |"),
        "{table}"
    );
    assert!(
        table.contains("| actions | message.history older 50: calls / p50"),
        "{table}"
    );
    assert!(
        table.contains("| end | client anomalies (errors, give-ups) | 0 |"),
        "{table}"
    );
    assert!(crate::run("nope", 3, 4, 2).is_err());
}
