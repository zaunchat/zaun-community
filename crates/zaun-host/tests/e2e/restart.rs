//! Step 8: B goes offline, A posts; the host process is killed, A posts; the host restarts
//! on the same data directory; A's pending post completes; B comes back, says hello, sends
//! `sync.resume` and gets both posts.

use super::flow::{hello, post, sent_ok};
use super::host_proc::HostProc;
use super::posts::Community;
use super::report::Report;
use super::{created_with, now_ms, raw_errors, raw_sent, response, sockets, wait};
use zaun_community_protocol::client::{ClientEvent, ProtocolError};

const WHILE_B_OFFLINE: &str = "posted while B was offline";
const WHILE_HOST_DOWN: &str = "posted while the host was down";

/// Runs step 8 against the running `host`, whose address must survive the restart.
pub fn restart(c: &mut Community, host: &mut HostProc, address: &str, report: &Report) {
    c.b.go_offline();
    let s1 = post(&mut c.a, c.id, c.general, WHILE_B_OFFLINE);
    wait(
        &mut [&mut c.owner, &mut c.a],
        90,
        "the post while B is offline",
        |p| response(p[1], s1.id).is_some() && !created_with(p[0], WHILE_B_OFFLINE).is_empty(),
    );
    report.line("restart: B offline; A posted; owner got it live");

    let t_kill = now_ms();
    host.kill();
    let s2 = post(&mut c.a, c.id, c.general, WHILE_HOST_DOWN);
    report.line(format!(
        "restart: host process killed; A sent {} text(s) for a post while it was down",
        s2.texts.len()
    ));
    // Let A's session run its retry timers while the host is away.
    let idle = now_ms() + 3_000;
    wait(&mut [&mut c.a], 10, "nothing", |_| now_ms() > idle);

    let (again, start_ms) = host.start();
    assert_eq!(
        again, address,
        "the host address changed across the restart"
    );
    let t_up = now_ms();
    report.line(format!(
        "restart: host process started again in {start_ms} ms, same address"
    ));
    wait(
        &mut [&mut c.owner, &mut c.a],
        120,
        "A's post after the restart",
        |p| response(p[1], s2.id).is_some(),
    );
    let (at, r) = response(&c.a, s2.id).unwrap();
    let refused = raw_errors(&c.a, t_kill, "HELLO_REQUIRED", s2.id);
    let hellos = raw_sent(&c.a, t_kill, "session.hello");
    let sends = raw_sent(&c.a, t_kill, "message.send");
    assert!(
        refused >= 1 && hellos >= 1,
        "no HELLO_REQUIRED / re-hello seen"
    );
    report.line(format!(
        "restart: A's post from while the host was down answered {} ms after the restart \
         (seq {}; this request was sent {sends} time(s) and refused {refused} time(s) with \
         HELLO_REQUIRED; {hellos} automatic re-hello)",
        at.saturating_sub(t_up),
        sent_ok(&r).sequence
    ));
    let pids = [std::process::id(), host.pid().unwrap()];
    let seen = sockets::assert_local(&pids, "after the restart");
    report.line(format!("sockets after the restart, all loopback: {seen:?}"));

    let t_back = now_ms();
    c.b.come_back();
    let hello_ms = hello(&mut c.b, 120);
    let ids = c.b.session.resume_request(now_ms()).unwrap();
    c.b.flush();
    let got = |p: &super::peer::Peer, m| !created_with(p, m).is_empty();
    wait(&mut c.all(), 120, "B's resume", |p| {
        got(p[2], WHILE_B_OFFLINE) && got(p[2], WHILE_HOST_DOWN)
    });
    let resumed = |p: &super::peer::Peer| response(p, ids[0]).filter(|(_, r)| r.result.is_ok());
    wait(&mut [&mut c.b], 60, "the resume response", |p| {
        resumed(p[0]).is_some()
    });
    let resume_at = resumed(&c.b).unwrap().0;
    let path = |m| {
        let at = created_with(&c.b, m)[0].0;
        if at == resume_at {
            "in the sync.resume page"
        } else {
            "pushed live"
        }
    };
    report.line(format!(
        "restart: B back: hello {hello_ms} ms; sync.resume ({} request(s)) answered ok; both missed \
         posts held {} ms after B reopened its store: {WHILE_B_OFFLINE:?} {}, {WHILE_HOST_DOWN:?} {}",
        ids.len(),
        now_ms() - t_back,
        path(WHILE_B_OFFLINE),
        path(WHILE_HOST_DOWN)
    ));
    let early = c.b.inbox.iter().filter(|(at, e)| {
        *at >= t_back && matches!(e, ClientEvent::ProtocolError(ProtocolError::NotReady))
    });
    report.line(format!(
        "restart: B dropped {} event(s) that arrived before its welcome; resume refilled them",
        early.count()
    ));
    for m in [WHILE_B_OFFLINE, WHILE_HOST_DOWN] {
        assert_eq!(created_with(&c.b, m).len(), 1, "B got {m:?} more than once");
    }
    let log = std::fs::read_to_string(host.log_path(host.starts)).unwrap();
    let line = log.lines().find(|l| l.contains("re-announcing"));
    report.line(format!(
        "restart: host log: {}",
        line.expect("no re-announce logged")
    ));
}
