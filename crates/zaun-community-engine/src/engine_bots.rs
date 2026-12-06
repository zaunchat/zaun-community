//! The engine's bot API for the host (ADR-0019): package bytes, the bots to load at start,
//! hosted bots' local connections, crash reports and the operator's `zaun-host bot` commands.

use serde_json::Value;
use zaun_community_protocol::ids::BotId;

mod operator;

/// A hosted bot as the host's registry update check sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostedBot {
    /// Its community.
    pub community: zaun_community_protocol::ids::CommunityId,
    /// Its card, as the operator sees it.
    pub card: zaun_community_protocol::command::object::BotCard,
    /// The running manifest's `update_url`.
    pub update_url: Option<String>,
    /// The package of an update waiting for the owner, if any.
    pub pending_sha3: Option<[u8; 32]>,
}

pub use operator::OperatorBotOp;

use crate::Engine;
use crate::bot_policy::{BOT_REF_PREFIX, BotEffect, BotLoad, PackageFiles};
use crate::conn::ConnState;
use crate::repo::{bots, connections};
use crate::service::bot as svc;
use crate::transport::{Control, Effects, TransportRef};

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
                conn.reassembler = zaun_community_protocol::framing::Reassembler::new();
                conn.flow.start_session(now);
                conn.answered.clear();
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
                // A hosted bot is online while its connection is (§10.5); it may set its
                // own status and activity after.
                self.host.presences.borrow_mut().set(
                    c,
                    row.member_id,
                    zaun_community_protocol::command::signal::PresenceStatus::Online,
                    None,
                    true,
                    now,
                );
                self.flush_presence(now, out);
            }
            Err(e) => {
                self.note(format!("open bot connection: {e}"));
                out.control.push(Control::Close(tref.clone()));
            }
        }
    }
}
