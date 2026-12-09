//! M3 live proof: the real engine in the real `zaun-host` process, an owner and two members,
//! each a `simplex_client::Client` wrapped in the protocol crate's sans-IO `Session`, over a
//! **local** smp-server only. Results: `docs/community-protocol/live-test-results.md`.
//!
//! ```sh
//! export SMP_SERVER_BIN=…/smp-server SMP_PORT=15237 SMP_DIR=$HOME/.cache/zaun-local-smp
//! export ZAUN_LIVE_SMP=$(scripts/local-smp/smp-server.sh start)   # smp://…@127.0.0.1:PORT
//! cargo test -p zaun-host --test it live_e2e:: -- --ignored --nocapture
//! scripts/local-smp/smp-server.sh stop
//! ```
//!
//! Steps: the host starts (creation allow-listed to the owner's community); the owner
//! connects, says hello, signs the genesis and delegation for the host key from `zaun-host id`
//! and creates the community; A and B redeem an invitation; A posts and B and the owner get
//! `message.created` (timed and counted); a duplicate is replayed; B goes offline, the host
//! process is killed and restarted on the same data directory, and B resumes. Every client
//! names only the local relay; every socket of the test and host processes is checked to
//! talk to loopback only. At the end the closed stores are read back to assert that each host
//! contact connection runs the post-quantum (KEM) double ratchet (ADR-0017).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::e2e;

use e2e::flow::{create, hello, invite, redeem, session};
use e2e::host_proc::HostProc;
use e2e::peer::Peer;
use e2e::posts::{self, Community};
use e2e::report::{Report, assert_no_presets};
use e2e::{local_smp, restart, run_dir};
use zaun_community_protocol::client::owner::{self, HostInfo};
use zaun_community_protocol::client::{Dialled, ExpectedHost, SessionConfig, member};
use zaun_community_protocol::crypto;

#[test]
#[ignore = "needs a local smp-server: set ZAUN_LIVE_SMP (scripts/local-smp)"]
fn an_owner_and_two_members_talk_through_a_restarted_host_over_a_local_relay() {
    let Some(smp) = local_smp() else {
        eprintln!("ZAUN_LIVE_SMP is not set; skipping");
        return;
    };
    let run = run_dir();
    let report = Report::new(&run);
    report.line(format!("run directory {}", run.display()));

    // 2. The host process, creation allow-listed to the community about to be made.
    let root = owner::generate_root_key().unwrap();
    let recovery = owner::generate_recovery_key().unwrap();
    let next = crypto::next_root_hash(&recovery.public_key());
    let community = crypto::community_id(&root.public_key(), &next);
    let mut host = HostProc::init(&run.join("host"), &smp, community);
    let (host_id, host_key) = host.id();
    let (address, start_ms) = host.start();
    report.line(format!(
        "host up in {start_ms} ms; address {} bytes",
        address.len()
    ));

    // 3–4. The owner: connect, hello, genesis + delegation for the host key, create.
    let mut expected = SessionConfig::new(ExpectedHost::Key(host_key.clone()), None);
    expected.dialled = Dialled::Address(address.clone());
    let mut owner = Peer::start("Owner", run.join("owner"), &smp, session(expected));
    let connect_ms = owner.connect(&address);
    let hello_ms = hello(&mut owner, 90);
    let welcome_texts = owner.raw_in.len();
    let info = HostInfo::new(host_key, vec![address.clone()]);
    assert_eq!(
        info.host_id().to_b64(),
        host_id,
        "`zaun-host id` is inconsistent"
    );
    let owner_key = member::generate_member_key().unwrap();
    let (general, create_ms, create_texts) =
        create(&mut owner, &root, &recovery, &owner_key, &info);
    report.line(format!(
        "owner: connect {connect_ms} ms, hello {hello_ms} ms (welcome in {welcome_texts} \
         text(s)), community.create {create_ms} ms (sent as {create_texts} text(s))"
    ));

    // 5. An invitation; A and B connect to the address in it and redeem.
    let link = invite(&mut owner, community);
    assert_eq!(link.host_address, address);
    let mut joined = Vec::new();
    for (name, dir) in [("MemberA", "a"), ("MemberB", "b")] {
        let mut m = Peer::start(name, run.join(dir), &smp, session(link.session_config()));
        let connect_ms = m.connect(&link.host_address);
        let redeem_ms = redeem(&mut m, &link, name);
        report.line(format!(
            "{name}: connect {connect_ms} ms, hello + invite.redeem {redeem_ms} ms"
        ));
        joined.push(m);
    }
    let (b, a) = (joined.pop().unwrap(), joined.pop().unwrap());
    let mut c = Community {
        owner,
        a,
        b,
        id: community,
        general,
    };

    let pids = [std::process::id(), host.pid().unwrap()];
    let seen = e2e::sockets::assert_local(&pids, "after the joins");
    report.line(format!(
        "sockets of the test and host processes, all loopback: {seen:?}"
    ));

    // 6–7. Posts, timed and counted; a duplicate retry is replayed.
    posts::measure(&mut c, &report, 5);
    posts::duplicate(&mut c, &report);

    // 8. B offline, host killed and restarted, B resumes.
    restart::restart(&mut c, &mut host, &address, &report);

    // 9. Shut down (the smp-server is stopped by the caller's script).
    for p in c.all() {
        p.go_offline();
    }
    host.kill();
    let logs = assert_no_presets(&run);
    report.line(format!(
        "no preset relay named in {logs} client and host logs"
    ));

    // ADR-0017: the PQ state of every connection, read back from the closed stores.
    let host_key = zaun_host::Passphrase::read_file(&run.join("host/simplex.key")).unwrap();
    let stores = [(
        "host",
        run.join("host/simplex"),
        host_key.expose().to_owned(),
    )];
    let members = ["owner", "a", "b"].map(|n| (n, run.join(n), e2e::peer::STORE_KEY.to_owned()));
    for (name, dir, key) in stores.into_iter().chain(members) {
        let conns = e2e::pq::connections(&dir, &key);
        for (line, _) in &conns {
            report.line(format!("pq {name}: {line}"));
        }
        let ratchets: Vec<bool> = conns.iter().filter_map(|(_, on)| *on).collect();
        assert!(!ratchets.is_empty(), "{name}: no contact connection");
        assert!(
            ratchets.iter().all(|on| *on),
            "{name}: a connection without PQ"
        );
    }
    report.line("pq: every contact connection's ratchet uses the KEM both ways");
    report.line("done");
}
