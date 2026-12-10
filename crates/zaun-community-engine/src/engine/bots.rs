//! The engine's bot API for the host (ADR-0019): package bytes, the bots to load at start,
//! hosted bots' local connections, crash reports and the operator's `zaun-host bot` commands.

use serde_json::Value;
use zaun_community_protocol::command::bot::{LogKind, LogLevel};
use zaun_community_protocol::command::object::BotState;
use zaun_community_protocol::envelope::ErrorBody;
use zaun_community_protocol::error_code::ErrorCode;
use zaun_community_protocol::ids::{BotId, CommunityId, MemberId};

use crate::Engine;
use crate::bot_policy::{BOT_REF_PREFIX, BotEffect, BotLoad, PackageFiles};
use crate::conn::ConnState;
use crate::repo::{bot_logs, bots, connections};
use crate::service::bots as svc;
use crate::transport::{Control, Effects, TransportRef};

/// The `host_meta` key holding the host version that last started bots (ADR-0021 §5).
pub const HOST_VERSION_KEY: &str = "bots.host_version";

/// How often one bot's refusals of one kind are noted in its log at most.
pub(crate) const REFUSAL_NOTE_MS: u64 = 10_000;

/// A hosted bot as the host's registry update check sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostedBot {
    /// Its community.
    pub community: CommunityId,
    /// Its card, as the operator sees it.
    pub card: zaun_community_protocol::command::object::BotCard,
    /// The running manifest's `update_url`.
    pub update_url: Option<String>,
    /// The package of an update waiting for the owner, if any.
    pub pending_sha3: Option<[u8; 32]>,
}

impl Engine {
    /// Where `bot.install` and `bot.update` read package attachments from.
    pub fn set_package_files(&mut self, files: Box<dyn PackageFiles>) {
        self.host.packages.0 = Some(files);
    }

    /// Where an app-sent `source` of `bot.install` and `bot.update` is verified.
    pub fn set_source_verifier(&mut self, verifier: Box<dyn crate::bot_source::SourceVerifier>) {
        self.host.sources.0 = Some(verifier);
    }

    /// Every enabled hosted bot, for the host to start after opening the engine. Empty when
    /// bots are off. A bot whose stored package fails its checks (unsigned where the host no
    /// longer allows that, or not the package its row names) stays stopped, with a note.
    #[must_use]
    pub fn hosted_bots(&mut self) -> Vec<BotLoad> {
        let Some(policy) = &self.host.bots else {
            return Vec::new();
        };
        let tx = self.db.conn();
        let mut skipped = Vec::new();
        let loads = bots::enabled_hosted(tx)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(c, row)| match svc::load_effect(tx, c, &row, policy) {
                Ok(Some(Control::Bot(BotEffect::Load(load)))) => Some(*load),
                Ok(_) => None,
                Err(e) => {
                    skipped.push(format!("bot {} not started: {e:?}", row.bot_id.to_b64()));
                    None
                }
            })
            .collect();
        for note in skipped {
            self.note(note);
        }
        loads
    }

    /// Starts again every `crashed` hosted bot when this host's version differs from the one
    /// that last started bots (`host_meta` key `bots.host_version`; ADR-0021 §5), so a bot
    /// broken by one upgrade comes back with the upgrade that fixes it. Call it before
    /// [`Self::hosted_bots`], which loads them; the effects are their announcements (their
    /// loads, if any, are [`Self::hosted_bots`]'s to make).
    pub fn revive_bots(&mut self) -> Effects {
        self.revive_bots_at(env!("CARGO_PKG_VERSION"))
    }

    /// [`Self::revive_bots`] for host version `version`.
    pub fn revive_bots_at(&mut self, version: &str) -> Effects {
        let mut out = Effects::default();
        if self.host.bots.is_none() {
            return out;
        }
        let seen: Option<Vec<u8>> = self
            .db
            .conn()
            .query_row(
                "SELECT v FROM host_meta WHERE k = ?1",
                [HOST_VERSION_KEY],
                |r| r.get(0),
            )
            .ok();
        if seen.as_deref() == Some(version.as_bytes()) {
            return out;
        }
        let crashed: Vec<(CommunityId, BotId)> = bots::all_hosted(self.db.conn())
            .unwrap_or_default()
            .into_iter()
            .filter(|(_, row)| row.state == BotState::Crashed)
            .map(|(c, row)| (c, row.bot_id))
            .collect();
        for (c, bot) in crashed {
            let (answer, fx) = self.run_operator(c, |ctx, c| {
                let row = svc::found(ctx, c, bot)?;
                svc::revive(ctx, c, row, version)?;
                Ok(Value::Null)
            });
            if let Err(e) = answer {
                self.note(format!("bot {} not revived: {e:?}", bot.to_b64()));
            }
            out.send.extend(fx.send);
            out.control.extend(
                fx.control
                    .into_iter()
                    .filter(|c| !matches!(c, Control::Bot(BotEffect::Load(_)))),
            );
        }
        let stored = self.db.transaction(|tx| {
            tx.execute(
                "INSERT INTO host_meta (k, v) VALUES (?1, ?2) ON CONFLICT (k) DO UPDATE SET v = ?2",
                rusqlite::params![HOST_VERSION_KEY, version.as_bytes()],
            )
            .map(|_| ())
        });
        if let Err(e) = stored {
            self.note(format!("bots: host version not stored: {e}"));
        }
        out
    }

    /// Every hosted bot of every community, for the host's registry update checks. Empty
    /// when bots are off.
    #[must_use]
    pub fn hosted_cards(&self) -> Vec<HostedBot> {
        let Some(policy) = &self.host.bots else {
            return Vec::new();
        };
        bots::all_hosted(self.db.conn())
            .unwrap_or_default()
            .into_iter()
            .map(|(community, row)| HostedBot {
                community,
                card: svc::card_for(&row, Some(policy), true),
                update_url: svc::manifest(&row).and_then(|m| m.update_url),
                pending_sha3: row.pending_sha3,
            })
            .collect()
    }

    /// The runtime gave up on bot `bot` after repeated crashes: it becomes `crashed`.
    pub fn bot_crashed(&mut self, bot: BotId) -> Effects {
        let Ok(Some((c, _))) = bots::find(self.db.conn(), bot) else {
            return Effects::default();
        };
        self.run_operator(c, |ctx, c| {
            let row = svc::found(ctx, c, bot)?;
            svc::crashed(ctx, c, row)?;
            Ok(Value::Null)
        })
        .1
    }

    /// Log entries the bot runtime reported (its `log.write` lines and its notes: traps,
    /// restarts, dropped lines, slow handlers), for `bot.logs`. Entries of bots that no longer
    /// exist are dropped; each bot keeps its newest 1 000 of the last 24 hours.
    pub fn bot_logs(&mut self, lines: &[(BotId, bot_logs::NewEntry)]) {
        let now = self.clock.now_ms();
        let saved = self.db.transaction(|tx| -> rusqlite::Result<()> {
            for (bot, entry) in lines {
                if let Some((c, _)) = bots::find(tx, *bot)? {
                    bot_logs::insert(tx, c, *bot, entry, now)?;
                }
            }
            Ok(())
        });
        if let Err(e) = saved {
            self.note(format!("bot logs: {e}"));
        }
    }

    /// A bot's command was refused for want of a permission or a grant (`FORBIDDEN`), or hit
    /// a rate limit: a host note in the bot's log, at most one of each per
    /// [`REFUSAL_NOTE_MS`]. Anyone else's refusal is no bot's concern.
    pub(crate) fn note_bot_refusal(
        &mut self,
        binding: Option<(CommunityId, MemberId)>,
        kind: &str,
        e: &ErrorBody,
        now: u64,
    ) {
        let what = match e.code {
            ErrorCode::Forbidden => LogKind::Refused,
            ErrorCode::RateLimited => LogKind::RateLimited,
            _ => return,
        };
        let Some((c, m)) = binding else {
            return;
        };
        let Ok(Some(row)) = bots::of_member(self.db.conn(), c, m) else {
            return;
        };
        let key = (row.bot_id, what == LogKind::RateLimited);
        if self
            .guard
            .bot_refusals
            .get(&key)
            .is_some_and(|at| now.saturating_sub(*at) < REFUSAL_NOTE_MS)
        {
            return;
        }
        self.guard.bot_refusals.insert(key, now);
        let detail = serde_json::to_string(e).unwrap_or_default();
        let entry = bot_logs::NewEntry {
            at: now,
            level: LogLevel::Warn,
            kind: Some(what),
            text: format!("{kind}: {detail}"),
        };
        let saved = self
            .db
            .transaction(|tx| bot_logs::insert(tx, c, row.bot_id, &entry, now));
        if let Err(e) = saved {
            self.note(format!("bot logs: {e}"));
        }
    }

    /// A hosted bot's local connection opened: bind it to the bot's member, or close it when
    /// the bot does not exist or does not run. Only the host's runtime opens `bot:` refs.
    pub(crate) fn open_bot(&mut self, tref: &TransportRef, now: u64, out: &mut Effects) {
        let bot = tref
            .0
            .strip_prefix(BOT_REF_PREFIX)
            .and_then(|s| BotId::from_b64(s).ok());
        let found = bot
            .and_then(|b| bots::find(self.db.conn(), b).ok().flatten())
            .filter(|(_, row)| self.host.bots.is_some() && bots::runs(row));
        let Some((c, row)) = found else {
            if let Some(old) = self.conns.remove(tref) {
                let _ = connections::delete(self.db.conn(), old.conn_id);
            }
            out.control.push(Control::Close(tref.clone()));
            return;
        };
        if let Some(conn) = self.conns.get_mut(tref) {
            if conn.binding == Some((c, row.member_id)) {
                // Restored from the database at startup (or opened again): the bot runs.
                conn.reassembler = zaun_community_protocol::framing::Reassembler::new();
                conn.flow.start_session(now);
                conn.answered.clear();
                self.bot_online(c, row.member_id, now, out);
                return;
            }
            if let Some(old) = self.conns.remove(tref) {
                let _ = connections::delete(self.db.conn(), old.conn_id);
            }
        }
        let db = self.db.conn();
        let bound = connections::insert_unbound(db, &tref.0, now, now)
            .and_then(|id| connections::bind(db, id, c, row.member_id, now).map(|()| id));
        match bound {
            Ok(id) => {
                let mut state = ConnState::new(id, tref.clone(), self.host.window);
                state.binding = Some((c, row.member_id));
                self.conns.insert(state);
                self.bot_online(c, row.member_id, now, out);
            }
            Err(e) => {
                self.note(format!("open bot connection: {e}"));
                out.control.push(Control::Close(tref.clone()));
            }
        }
    }

    /// A hosted bot is online while its connection is open (§10.5), from the moment it
    /// loads, idle or not; a status and activity it set itself are kept.
    fn bot_online(&mut self, c: CommunityId, m: MemberId, now: u64, out: &mut Effects) {
        {
            let mut presences = self.host.presences.borrow_mut();
            if !presences.has(c, m) {
                presences.set(
                    c,
                    m,
                    zaun_community_protocol::command::signal::PresenceStatus::Online,
                    None,
                    true,
                    now,
                );
            }
        }
        self.flush_presence(now, out);
    }
}
