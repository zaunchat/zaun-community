//! Workload steps that take several round trips: an attachment (declare, send the file, post,
//! another member downloads and compares), a passer-by who joins and later leaves, and a
//! giveaway that must end exactly once.

use serde_json::{Value, json};
use simplex_client::types::{self, model::ChatRef};
use zaun_community_protocol::b64;
use zaun_community_protocol::command::attachment;
use zaun_community_protocol::crypto;
use zaun_community_protocol::ids::AttachmentId;
use zaun_host::transport::TransportEvent;

use super::ledger::Msg;
use super::member::{Ev, Tag};
use super::util::now_ms;
use super::world::World;

#[derive(Debug, Clone)]
pub enum Stage {
    Declared,
    Sending(String),
    Posting(String, usize),
    Downloading { att: String, by: usize },
    Offered { att: String, by: usize, item: i64 },
    Done,
}

#[derive(Debug, Clone)]
pub enum Job {
    Attachment {
        from: usize,
        channel: String,
        bytes: std::sync::Arc<Vec<u8>>,
        stage: Stage,
        started: u64,
        keep: bool,
    },
    /// A passer-by (client index) who leaves at `leave_at`.
    Passerby {
        idx: usize,
        leave_at: u64,
        done: bool,
    },
    /// A ticket `by` opened at `opened`: its channel once the Tickets bot made it, closed at
    /// `close_at`.
    Ticket {
        by: usize,
        opened: u64,
        channel: Option<String>,
        close_at: u64,
        /// When `/ticket close` went.
        closed: Option<u64>,
        /// Checked (passed or failed).
        done: bool,
    },
    Giveaway {
        number: Option<u64>,
        channel: String,
        message: Option<String>,
        started: u64,
        ends_at: u64,
        entered: bool,
        checked: bool,
    },
}

/// Seconds an attachment may take end to end (plus any disruption in between).
const ATTACHMENT_SECS: u64 = 420;

impl World {
    pub fn start_attachment(&mut self, from: usize, channel: String, size: usize, keep: bool) {
        let seed = self.rng.next_u64();
        let bytes: Vec<u8> = (0..size)
            .map(|i| ((i as u64).wrapping_mul(seed | 1) >> 7) as u8)
            .collect();
        let j = self.jobs.len();
        let body = json!({
            "name": format!("soak-{j}.bin"),
            "size": bytes.len(),
            "mime": "application/octet-stream",
            "sha3_256": b64::encode(&crypto::content_hash(&bytes)),
            "keep": keep,
        });
        if self.members[from]
            .send("attachment.upload", body, Some(&channel), Tag::Job(j))
            .is_err()
        {
            return;
        }
        self.jobs.push(Job::Attachment {
            from,
            channel,
            bytes: std::sync::Arc::new(bytes),
            stage: Stage::Declared,
            started: now_ms(),
            keep,
        });
    }

    pub fn job_answer(&mut self, j: usize, who: usize, result: Result<Value, Value>) {
        let Some(job) = self.jobs.get(j).cloned() else {
            return;
        };
        match job {
            Job::Attachment {
                from,
                channel,
                bytes,
                stage,
                keep,
                ..
            } => {
                match (stage, result) {
                    (Stage::Declared, Ok(v)) => {
                        let att = v["attachment_id"].as_str().unwrap_or_default().to_owned();
                        let path = self.members[from].peer.dir.join(format!("upload-{j}.bin"));
                        std::fs::write(&path, &*bytes).unwrap();
                        let friend = self.members[from].peer.friend;
                        let id = AttachmentId::from_b64(&att).unwrap();
                        let sent =
                            self.members[from]
                                .peer
                                .client
                                .request(types::Request::SendFile {
                                    chat: ChatRef::Direct(friend),
                                    path,
                                    kind: types::FileKind::File,
                                    preview: None,
                                    duration: None,
                                    text: attachment::caption(id),
                                });
                        if let Err(e) = sent {
                            self.f
                                .fail("attachment.verify", format!("job {j}: SendFile: {e:?}"));
                            self.set_stage(j, Stage::Done);
                            return;
                        }
                        self.set_stage(j, Stage::Sending(att));
                    }
                    (Stage::Posting(att, m), r) => {
                        self.ledger.posted(m, &r);
                        match r {
                            Ok(_) => {
                                let by = self.pick_other(from);
                                let Some(by) = by else {
                                    self.set_stage(j, Stage::Done);
                                    return;
                                };
                                let body = json!({"attachment_id": att});
                                if self.members[by]
                                    .send("attachment.download", body, Some(&channel), Tag::Job(j))
                                    .is_ok()
                                {
                                    self.set_stage(j, Stage::Downloading { att, by });
                                }
                            }
                            Err(e) => {
                                self.f.fail(
                                    "attachment.verify",
                                    format!(
                                        "job {j} (keep {keep}): posting the attachment failed: {e}"
                                    ),
                                );
                                self.set_stage(j, Stage::Done);
                            }
                        }
                    }
                    (Stage::Downloading { .. }, Ok(_)) => {}
                    (stage, Err(e)) => {
                        let code = e["code"].as_str().unwrap_or_default();
                        // Refusals the soak cannot avoid (a member's rate) end the job quietly.
                        if code == "RATE_LIMITED" {
                            self.set_stage(j, Stage::Done);
                            return;
                        }
                        self.f.fail(
                        "attachment.verify",
                        format!("job {j} (keep {keep}, {} bytes) at {stage:?}: {e} (by client {who})", bytes.len()),
                    );
                        self.set_stage(j, Stage::Done);
                    }
                    _ => {}
                }
            }
            Job::Giveaway { .. } | Job::Passerby { .. } | Job::Ticket { .. } => {}
        }
    }

    fn set_stage(&mut self, j: usize, s: Stage) {
        if let Some(Job::Attachment { stage, .. }) = self.jobs.get_mut(j) {
            *stage = s;
        }
    }

    /// A core client other than `not`, ready now.
    pub fn pick_other(&mut self, not: usize) -> Option<usize> {
        let ready: Vec<usize> = (0..self.members.len())
            .filter(|&i| i != not && self.members[i].core && self.members[i].ready())
            .collect();
        (!ready.is_empty()).then(|| ready[self.rng.below(ready.len())])
    }

    pub fn job_event(&mut self, i: usize, ev: &Ev) {
        if ev.kind != "attachment.updated" {
            return;
        }
        let att = ev.body["attachment_id"].as_str().unwrap_or_default();
        let stored = ev.body["availability"] == "stored";
        for j in 0..self.jobs.len() {
            let Job::Attachment {
                from,
                channel,
                stage: Stage::Sending(a),
                ..
            } = &self.jobs[j]
            else {
                continue;
            };
            if a != att || *from != i || !stored {
                continue;
            }
            let (from, channel, a) = (*from, channel.clone(), a.clone());
            let n = self.ledger.token();
            let content = format!("soak#{n} {} attachment", self.members[from].name);
            let m = self.ledger.post(Msg {
                channel: channel.clone(),
                author: from,
                content: content.clone(),
                sent_at: now_ms(),
                id: None,
                seq: None,
                refused: false,
                deleted_by_test: false,
                expect_bot_delete: false,
                counting: false,
                edited_to: None,
                attachment: Some(a.clone()),
            });
            let body = json!({"content": content, "attachments": [a]});
            if self.members[from]
                .send("message.send", body, Some(&channel), Tag::Job(j))
                .is_ok()
            {
                self.set_stage(j, Stage::Posting(a, m));
            } else {
                self.ledger.msgs[m].refused = true;
                self.set_stage(j, Stage::Done);
            }
        }
    }

    /// Advances jobs that wait on the transport (file offers and arrivals) and on time.
    pub fn tick_jobs(&mut self) {
        let now = now_ms();
        for j in 0..self.jobs.len() {
            match self.jobs[j].clone() {
                Job::Attachment {
                    stage,
                    started,
                    bytes,
                    keep,
                    ..
                } => {
                    match &stage {
                        Stage::Downloading { att, by } => {
                            let caption = attachment::caption(AttachmentId::from_b64(att).unwrap());
                            let item =
                                self.members[*by]
                                    .peer
                                    .files
                                    .iter()
                                    .find_map(|(_, e)| match e {
                                        TransportEvent::FileOffered {
                                            item, caption: c, ..
                                        } if *c == caption => Some(*item),
                                        _ => None,
                                    });
                            if let Some(item) = item {
                                let friend = self.members[*by].peer.friend;
                                let _ = self.members[*by].peer.client.request(
                                    types::Request::ReceiveFile {
                                        chat: ChatRef::Direct(friend),
                                        item,
                                    },
                                );
                                self.set_stage(
                                    j,
                                    Stage::Offered {
                                        att: att.clone(),
                                        by: *by,
                                        item,
                                    },
                                );
                            }
                        }
                        Stage::Offered { by, item, .. } => {
                            let arrived =
                                self.members[*by]
                                    .peer
                                    .files
                                    .iter()
                                    .find_map(|(_, e)| match e {
                                        TransportEvent::FileArrived {
                                            item: got, path, ..
                                        } if got == item => Some(Ok(path.clone())),
                                        TransportEvent::FileFailed { item: got, .. }
                                            if got == item =>
                                        {
                                            Some(Err(format!("{e:?}")))
                                        }
                                        _ => None,
                                    });
                            match arrived {
                                Some(Ok(path)) => {
                                    let got = std::fs::read(&path).unwrap_or_default();
                                    let ok = got == *bytes;
                                    let (n, size) = (got.len(), bytes.len());
                                    self.f.check("attachment.verify", ok, || {
                                        format!("job {j} (keep {keep}): downloaded {n} bytes differ from the {size} uploaded")
                                    });
                                    let ms = now.saturating_sub(started);
                                    let calm = self.calm();
                                    let kind = if size > 100_000 {
                                        "attachment (large, end to end)"
                                    } else {
                                        "attachment (small, end to end)"
                                    };
                                    self.ledger.latency(kind, ms, calm);
                                    let _ = std::fs::remove_file(&path);
                                    self.set_stage(j, Stage::Done);
                                }
                                Some(Err(e)) => {
                                    self.f.fail(
                                        "attachment.verify",
                                        format!("job {j} (keep {keep}): the download failed: {e}"),
                                    );
                                    self.set_stage(j, Stage::Done);
                                }
                                None => {}
                            }
                        }
                        _ => {}
                    }
                    let stage = match &self.jobs[j] {
                        Job::Attachment { stage, .. } => stage.clone(),
                        _ => unreachable!(),
                    };
                    let limit = ATTACHMENT_SECS * 1000;
                    if !matches!(stage, Stage::Done) && now > started + limit && self.calm() {
                        self.f.fail(
                            "attachment.verify",
                            format!(
                                "job {j} (keep {keep}, {} bytes) stuck at {stage:?} after {} s",
                                bytes.len(),
                                (now - started) / 1000
                            ),
                        );
                        self.set_stage(j, Stage::Done);
                    }
                }
                Job::Passerby {
                    idx,
                    leave_at,
                    done,
                } => {
                    if !done && now >= leave_at {
                        self.passerby_leaves(j, idx);
                    }
                }
                Job::Giveaway { .. } => self.tick_giveaway(j),
                Job::Ticket { .. } => self.tick_ticket(j),
            }
        }
    }
}
