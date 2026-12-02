//! Steps 6 and 7: A posts and everyone hears it (timed, counted); a duplicate is replayed.

use zaun_community_engine::conn::REPEAT_QUIET_MS;
use zaun_community_protocol::ids::{ChannelId, CommunityId};

use super::flow::{post, sent_ok};
use super::peer::Peer;
use super::report::{Report, spread};
use super::{created_with, now_ms, raw_responses, response, wait};

/// The owner, members A and B, and where they talk.
pub struct Community {
    pub owner: Peer,
    pub a: Peer,
    pub b: Peer,
    pub id: CommunityId,
    pub general: ChannelId,
}

impl Community {
    /// `[owner, a, b]`.
    pub fn all(&mut self) -> [&mut Peer; 3] {
        [&mut self.owner, &mut self.a, &mut self.b]
    }

    fn texts_in(&self) -> [usize; 3] {
        [
            self.owner.raw_in.len(),
            self.a.raw_in.len(),
            self.b.raw_in.len(),
        ]
    }

    /// A posts `content` and waits until A has its response and B and the owner the event.
    pub fn post_heard(&mut self, content: &str) -> Heard {
        let before = self.texts_in();
        let s = post(&mut self.a, self.id, self.general, content);
        let heard = |p: &Peer| !created_with(p, content).is_empty();
        wait(&mut self.all(), 90, content, |p| {
            response(p[1], s.id).is_some() && heard(p[0]) && heard(p[2])
        });
        let (resp_at, r) = response(&self.a, s.id).unwrap();
        let at = |p: &Peer| created_with(p, content)[0].0 - s.at;
        let after = self.texts_in();
        Heard {
            response_ms: resp_at - s.at,
            to_b_ms: at(&self.b),
            to_owner_ms: at(&self.owner),
            seq: sent_ok(&r).sequence,
            texts_out: s.texts.len(),
            texts_in: [0, 1, 2].map(|i| after[i] - before[i]),
        }
    }
}

/// One post, measured from A's send.
pub struct Heard {
    pub response_ms: u64,
    pub to_b_ms: u64,
    pub to_owner_ms: u64,
    /// Its `channel_seq`.
    pub seq: u64,
    /// Transport texts A sent for it.
    pub texts_out: usize,
    /// Transport texts owner, A and B received until all three had it.
    pub texts_in: [usize; 3],
}

/// Step 6: `n` posts by A, each timed and counted.
pub fn measure(c: &mut Community, report: &Report, n: usize) {
    let (mut rtt, mut to_b, mut to_owner) = (Vec::new(), Vec::new(), Vec::new());
    for i in 0..n {
        let h = c.post_heard(&format!("live post {i} from A"));
        rtt.push(h.response_ms);
        to_b.push(h.to_b_ms);
        to_owner.push(h.to_owner_ms);
        let [in_o, in_a, in_b] = h.texts_in;
        report.line(format!(
            "post {i} (channel_seq {}): A sent {} text(s); A response +{} ms; B event +{} ms; \
             owner event +{} ms; texts received owner/A/B {in_o}/{in_a}/{in_b}",
            h.seq, h.texts_out, h.response_ms, h.to_b_ms, h.to_owner_ms
        ));
    }
    report.line(format!("A send→response: {}", spread(&rtt)));
    report.line(format!("A send→B message.created: {}", spread(&to_b)));
    report.line(format!(
        "A send→owner message.created: {}",
        spread(&to_owner)
    ));
}

/// Step 7: the same `message.send` frames again, right away, are not answered (the first answer
/// is still taken as on its way, §7.3); once the quiet window has passed they are answered
/// with the stored response. Neither creates a second message.
pub fn duplicate(c: &mut Community, report: &Report) {
    let probe = "duplicate probe";
    let s = post(&mut c.a, c.id, c.general, probe);
    wait(&mut c.all(), 90, "the probe", |p| {
        response(p[1], s.id).is_some()
    });
    let first = sent_ok(&response(&c.a, s.id).unwrap().1);
    let answered = now_ms();
    for text in &s.texts {
        c.a.send_raw(text);
    }
    let soon = now_ms() + 3_000;
    wait(&mut c.all(), 10, "a quiet moment", |_| now_ms() >= soon);
    assert_eq!(
        raw_responses(&c.a, s.id).len(),
        1,
        "a resend while the answer is on its way is not answered again"
    );
    let quiet_until = answered + REPEAT_QUIET_MS;
    wait(&mut c.all(), 40, "the end of the quiet window", |_| {
        now_ms() >= quiet_until
    });
    let t_dup = now_ms();
    for text in &s.texts {
        c.a.send_raw(text);
    }
    wait(&mut c.all(), 90, "the replayed response", |p| {
        raw_responses(p[1], s.id).len() >= 2
    });
    let raws = raw_responses(&c.a, s.id);
    assert_eq!(
        raws[0], raws[1],
        "the replay must be the stored response, byte for byte"
    );
    report.line(format!(
        "duplicate: replayed response in {} ms, identical to the first (message_id {:?}, seq {})",
        now_ms() - t_dup,
        first.message_id,
        first.sequence
    ));
    let next_seq = c.post_heard("after the duplicate").seq;
    assert_eq!(
        next_seq,
        first.sequence + 1,
        "the duplicate created a message"
    );
    for p in [&c.owner, &c.b] {
        assert_eq!(
            created_with(p, probe).len(),
            1,
            "{} saw the probe twice",
            p.name
        );
    }
    report.line(format!(
        "duplicate: next post got channel_seq {next_seq} = probe + 1; B and owner saw the probe once"
    ));
}
