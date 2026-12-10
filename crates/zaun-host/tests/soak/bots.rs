//! Hosted bots: the recorder (built here into a `.zbot`) and the official bots that exercise
//! the risky paths (Counting, Moderation, Welcome, Giveaway, Tickets), installed through the
//! operator CLI as an operator would, set up through their slash commands, and checked.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use zaun_community_protocol::crypto::{SecretKey, content_hash};
use zaun_community_protocol::signed::{BotPackage, write_unsigned_package};

use super::jobs::Job;
use super::member::Tag;
use super::util::now_ms;
use super::world::World;

/// The recorder's app id.
pub const RECORDER: &str = "dev.zaun.soak.recorder";

#[derive(Debug, Clone)]
pub struct Installed {
    pub app_id: String,
    pub bot_id: String,
    pub member_id: String,
    pub at: u64,
}

#[derive(Debug, Clone, Default)]
pub struct Counting {
    pub channel: String,
    /// The next number to post.
    pub next: u64,
    /// The move in flight (ledger index) and whether it is a deliberate wrong one.
    pub in_flight: Option<(usize, bool)>,
}

#[derive(Default)]
pub struct Bots {
    pub installed: Vec<Installed>,
    /// Command name → (command id, bot id).
    pub commands: HashMap<String, (String, String)>,
    pub counting: Option<Counting>,
    pub welcome_channel: Option<String>,
    pub giveaway_channel: Option<String>,
    /// The recorder's store (its SQLite file), once found.
    pub recorder_store: Option<PathBuf>,
    /// When the recorder's counts were last read, and what they were.
    pub recorder_counts: BTreeMap<String, u64>,
    pub giveaways: u32,
    /// `/tickets setup` went through.
    pub tickets: bool,
    /// Members who opened a ticket.
    pub ticket_openers: std::collections::HashSet<usize>,
}

impl Bots {
    pub fn by_app(&self, app: &str) -> Option<&Installed> {
        self.installed.iter().find(|b| b.app_id == app)
    }
}

/// The recorder as an unsigned `.zbot` (the host allows unsigned packages in the soak).
fn recorder_package(component: &[u8]) -> Vec<u8> {
    let manifest = json!({
        "app_id": RECORDER, "version": "1.0.0", "name": "Recorder",
        "description": "Records every event it gets (Zaun soak test).",
        // VIEW_CHANNEL
        "permissions": "1",
        "events": ["messages", "reactions", "members", "channels"],
        "capabilities": {"message_content": true, "members": true, "storage_bytes": 33_554_432},
    });
    let bytes = serde_json::to_vec(&manifest).unwrap();
    let header = BotPackage {
        app_id: RECORDER.into(),
        version: "1.0.0".into(),
        publisher_key: Some(SecretKey::generate().unwrap().public_key()),
        world: "zaun:bot/bot@1.0.0".into(),
        manifest_sha3: content_hash(&bytes),
        component_sha3: content_hash(component),
        created_at: 1,
    };
    write_unsigned_package(&header, &bytes, component).unwrap()
}

/// The official packages in `dir`: (app id, file, sha3 hex from the catalog).
fn official(dir: &Path) -> Vec<(String, PathBuf, String)> {
    let catalog: Value = std::fs::read(dir.join("catalog.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or(Value::Null);
    let mut out = Vec::new();
    for b in catalog["bots"].as_array().into_iter().flatten() {
        let app = b["app_id"].as_str().unwrap_or_default().to_owned();
        let file = dir.join(format!("{app}.zbot"));
        let sha3 = b["latest"]["stable"]["sha3"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        if file.exists() {
            out.push((app, file, sha3));
        }
    }
    out
}

/// Finds a recorder store: a SQLite file with a `kv` table under `dir` whose path names `bot`.
fn find_store(dir: &Path, bot: &str) -> Option<PathBuf> {
    let mut stack = vec![dir.to_owned()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).ok()?.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.to_string_lossy().contains(bot)
                && !p.to_string_lossy().ends_with("-wal")
                && !p.to_string_lossy().ends_with("-shm")
                && let Ok(c) = rusqlite::Connection::open_with_flags(
                    &p,
                    rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
                )
                && c.query_row("SELECT count(*) FROM kv", [], |r| r.get::<_, i64>(0))
                    .is_ok()
            {
                return Some(p);
            }
        }
    }
    None
}

impl World {
    /// Installs the recorder and the official bots, then sets up Counting, Welcome and the
    /// giveaway channel through their slash commands.
    pub fn install_bots(&mut self) {
        let community = self.community.to_b64();
        let bots_dir = self.run.join("bots");
        std::fs::create_dir_all(&bots_dir).unwrap();
        let mut packages: Vec<(String, PathBuf, Option<String>)> = Vec::new();
        if let Some(wasm) = self.cfg.recorder.clone() {
            let component = std::fs::read(&wasm).unwrap();
            let file = bots_dir.join("recorder.zbot");
            std::fs::write(&file, recorder_package(&component)).unwrap();
            packages.push((RECORDER.into(), file, None));
        }
        if let Some(dir) = self.cfg.bots_dir.clone() {
            for (app, file, sha3) in official(&dir) {
                packages.push((app, file, Some(sha3)));
            }
        }
        for (app, file, sha3) in packages {
            let f = file.to_str().unwrap().to_owned();
            let mut args = vec!["install", "--community", &community, "--grant-all", "--yes"];
            if let Some(s) = sha3.as_deref() {
                args.extend(["--sha3", s]);
            }
            args.push(&f);
            match self.host.bot(&args) {
                Ok(v) => {
                    let bot_id = v["bot_id"]
                        .as_str()
                        .or_else(|| v["bot"]["bot_id"].as_str())
                        .unwrap_or_default()
                        .to_owned();
                    let member_id = v["member_id"]
                        .as_str()
                        .or_else(|| v["bot"]["member_id"].as_str())
                        .unwrap_or_default()
                        .to_owned();
                    self.ledger.bot_members.insert(member_id.clone());
                    self.event(format!(
                        "installed {app} as bot {bot_id} (member {member_id})"
                    ));
                    self.bots.installed.push(Installed {
                        app_id: app,
                        bot_id,
                        member_id,
                        at: now_ms(),
                    });
                    self.f.pass("soak.harness");
                }
                Err(e) => self
                    .f
                    .fail("soak.harness", format!("installing {app}: {e}")),
            }
        }
        // Their commands register as they start.
        self.idle(8_000);
        self.load_commands();
        self.setup_counting();
        self.setup_welcome();
        self.setup_tickets();
    }

    fn setup_tickets(&mut self) {
        if !self.bots.commands.contains_key("tickets") {
            return;
        }
        let general = self.chans[0].id.clone();
        match self.slash(0, "tickets", "setup", json!([]), &general) {
            Ok(_) => {
                self.bots.tickets = true;
                self.event("Tickets: set up");
            }
            Err(e) => self.f.fail("soak.harness", format!("/tickets setup: {e}")),
        }
        self.idle(3_000);
    }

    /// A member opens a ticket (one open at a time, one per member: the bot's default limit
    /// is one open ticket each); it is closed a little later.
    pub fn open_ticket(&mut self, who: usize) {
        // m1 and m2 open the tickets (they never get the soak role).
        if !self.bots.tickets
            || !self.calm()
            || !(1..=2).contains(&who)
            || self.bots.ticket_openers.contains(&who)
        {
            return;
        }
        let busy = self
            .jobs
            .iter()
            .any(|j| matches!(j, Job::Ticket { done: false, .. }));
        if busy {
            return;
        }
        let Some((id, _)) = self.bots.commands.get("ticket").cloned() else {
            return;
        };
        let n = self.ledger.token();
        let body = json!({"type": 2, "data": {"command_id": id, "options": [
            {"name": "open", "type": 1, "options": [{"name": "reason", "type": 3, "value": format!("soak ticket {n}")}]}
        ]}});
        let general = self.chans[0].id.clone();
        if self.members[who]
            .send("interaction.create", body, Some(&general), Tag::None)
            .is_ok()
        {
            self.bots.ticket_openers.insert(who);
            let close_at = now_ms() + self.rng.range(20_000, 60_000);
            self.jobs.push(Job::Ticket {
                by: who,
                opened: now_ms(),
                channel: None,
                close_at,
                closed: None,
                done: false,
            });
            let name = self.members[who].name;
            self.event(format!("{name} opens a ticket"));
        }
    }

    fn ticket_done(&mut self, j: usize) {
        if let Some(Job::Ticket { done, .. }) = self.jobs.get_mut(j) {
            *done = true;
        }
    }

    pub fn tick_ticket(&mut self, j: usize) {
        let Some(Job::Ticket {
            by,
            opened,
            channel,
            close_at,
            closed,
            done,
        }) = self.jobs.get(j).cloned()
        else {
            return;
        };
        if done {
            return;
        }
        let Some(bot) = self.bots.by_app("chat.zaun.tickets").cloned() else {
            return;
        };
        let name = self.members[by].name;
        match (channel, closed) {
            (None, _) => {
                let taken: Vec<String> = self
                    .jobs
                    .iter()
                    .filter_map(|j| match j {
                        Job::Ticket {
                            channel: Some(c), ..
                        } => Some(c.clone()),
                        _ => None,
                    })
                    .collect();
                let made = self
                    .ledger
                    .bot_channels
                    .iter()
                    .find(|(c, a, at)| *a == bot.member_id && *at >= opened && !taken.contains(c))
                    .map(|(c, ..)| c.clone());
                if let Some(c) = made {
                    if let Some(Job::Ticket { channel, .. }) = self.jobs.get_mut(j) {
                        *channel = Some(c);
                    }
                } else if now_ms() > opened + 120_000 && self.host_up {
                    self.f.fail(
                        "tickets.once",
                        format!("{name}'s ticket made no channel in 120 s"),
                    );
                    self.ticket_done(j);
                }
            }
            (Some(c), None) if now_ms() >= close_at && self.members[by].ready() => {
                let Some((id, _)) = self.bots.commands.get("ticket").cloned() else {
                    return;
                };
                let body = json!({"type": 2, "data": {"command_id": id, "options": [{"name": "close", "type": 1}]}});
                if self.members[by]
                    .send("interaction.create", body, Some(&c), Tag::None)
                    .is_ok()
                    && let Some(Job::Ticket { closed, .. }) = self.jobs.get_mut(j)
                {
                    *closed = Some(now_ms());
                }
            }
            (Some(c), Some(at)) => {
                // Closed: the bot renames the channel (`closed-…`).
                let renamed = self
                    .ledger
                    .bot_channel_updates
                    .iter()
                    .any(|(ch, t)| *ch == c && *t >= at);
                if renamed {
                    self.f.pass("tickets.once");
                    self.ticket_done(j);
                } else if now_ms() > at + 120_000 && self.host_up {
                    self.f.fail(
                        "tickets.once",
                        format!("{name}'s ticket {c} was not closed 120 s after /ticket close"),
                    );
                    self.ticket_done(j);
                }
            }
            (Some(_), None) => {}
        }
    }

    /// Each ticket made one channel: the Tickets bot made no more channels than tickets.
    pub fn final_tickets(&mut self) {
        let Some(bot) = self.bots.by_app("chat.zaun.tickets").cloned() else {
            return;
        };
        let tickets = self
            .jobs
            .iter()
            .filter(|j| {
                matches!(
                    j,
                    Job::Ticket {
                        channel: Some(_),
                        ..
                    }
                )
            })
            .count();
        let made: Vec<&(String, String, u64)> = self
            .ledger
            .bot_channels
            .iter()
            .filter(|(_, a, _)| *a == bot.member_id)
            .collect();
        // `/tickets setup` makes its category too.
        let extra = made.len().saturating_sub(tickets + 1);
        self.f.check("tickets.once", extra == 0, || {
            format!(
                "the Tickets bot made {} channels for {tickets} tickets (and the setup's category)",
                made.len()
            )
        });
    }

    pub fn load_commands(&mut self) {
        let general = self.chans[0].id.clone();
        for _ in 0..10 {
            match self.call(0, "command.list", json!({}), Some(&general), 60) {
                Ok(v) => {
                    for c in v["commands"].as_array().into_iter().flatten() {
                        let name = c["name"].as_str().unwrap_or_default().to_owned();
                        let id = c["command_id"].as_str().unwrap_or_default().to_owned();
                        let bot = c["bot_id"].as_str().unwrap_or_default().to_owned();
                        self.bots.commands.insert(name, (id, bot));
                    }
                }
                Err(e) => self.f.fail("soak.harness", format!("command.list: {e}")),
            }
            let want = ["counting-admin", "welcome", "giveaway"];
            let official = self
                .bots
                .installed
                .iter()
                .any(|b| b.app_id.starts_with("chat.zaun."));
            if !official || want.iter().all(|w| self.bots.commands.contains_key(*w)) {
                break;
            }
            self.idle(3_000);
        }
        let mut names: Vec<&String> = self.bots.commands.keys().collect();
        names.sort();
        self.log.line(format!("commands: {names:?}"));
    }

    /// Runs `/name sub …` as `who` in `channel`.
    pub fn slash(
        &mut self,
        who: usize,
        name: &str,
        sub: &str,
        options: Value,
        channel: &str,
    ) -> Result<Value, String> {
        let (id, _) = self
            .bots
            .commands
            .get(name)
            .cloned()
            .ok_or_else(|| format!("no /{name} command"))?;
        let body = json!({"type": 2, "data": {"command_id": id, "options": [
            {"name": sub, "type": 1, "options": options}
        ]}});
        self.call(who, "interaction.create", body, Some(channel), 60)
    }

    fn setup_counting(&mut self) {
        let Some(ch) = self.chan("counting") else {
            return;
        };
        if !self.bots.commands.contains_key("counting-admin") {
            return;
        }
        let r = self.slash(
            0,
            "counting-admin",
            "set-channel",
            json!([{"name": "channel", "type": 7, "value": ch}]),
            &ch,
        );
        match r {
            Ok(_) => {
                self.bots.counting = Some(Counting {
                    channel: ch,
                    next: 1,
                    in_flight: None,
                });
                self.event("Counting: #counting set as the counting channel");
            }
            Err(e) => self
                .f
                .fail("soak.harness", format!("/counting-admin set-channel: {e}")),
        }
        self.idle(3_000);
    }

    fn setup_welcome(&mut self) {
        let Some(ch) = self.chan("welcome") else {
            return;
        };
        if !self.bots.commands.contains_key("welcome") {
            return;
        }
        match self.slash(
            0,
            "welcome",
            "channel",
            json!([{"name": "channel", "type": 7, "value": ch}]),
            &ch,
        ) {
            Ok(_) => {
                self.bots.welcome_channel = Some(ch);
                self.event("Welcome: #welcome set");
            }
            Err(e) => self
                .f
                .fail("soak.harness", format!("/welcome channel: {e}")),
        }
        if let Some(g) = self.chan("giveaways")
            && self.bots.commands.contains_key("giveaway")
        {
            self.bots.giveaway_channel = Some(g);
        }
    }

    pub fn chan(&self, name: &str) -> Option<String> {
        self.chans
            .iter()
            .chain(&self.extra)
            .find(|c| c.name == name)
            .map(|c| c.id.clone())
    }

    /// One counting move: the next number (or now and then a deliberately wrong one, which the
    /// bot must delete), one at a time.
    pub fn count_move(&mut self, who: usize) {
        let Some(mut c) = self.bots.counting.clone() else {
            return;
        };
        if let Some((m, wrong)) = c.in_flight {
            let msg = &self.ledger.msgs[m];
            if msg.id.is_some() {
                if !wrong {
                    c.next += 1;
                }
                c.in_flight = None;
            } else if msg.refused {
                c.in_flight = None;
            } else {
                return;
            }
        }
        let wrong = self.rng.chance(0.08);
        let n = if wrong { c.next + 3 } else { c.next };
        if let Some(m) = self.post_text(who, &c.channel.clone(), n.to_string(), true, wrong) {
            c.in_flight = Some((m, wrong));
        }
        self.bots.counting = Some(c);
    }

    /// Starts a giveaway that ends in `secs`.
    pub fn start_giveaway(&mut self, secs: u64) {
        let Some(ch) = self.bots.giveaway_channel.clone() else {
            return;
        };
        self.bots.giveaways += 1;
        let prize = format!("soak prize {}", self.bots.giveaways);
        let opts = json!([
            {"name": "prize", "type": 3, "value": prize},
            {"name": "duration", "type": 3, "value": format!("{secs}s")},
            {"name": "winners", "type": 4, "value": 1},
        ]);
        match self.slash(0, "giveaway", "start", opts, &ch) {
            Ok(_) => {
                self.event(format!("giveaway '{prize}' started, ends in {secs} s"));
                self.jobs.push(Job::Giveaway {
                    number: None,
                    channel: ch,
                    message: None,
                    started: now_ms(),
                    ends_at: now_ms() + secs * 1000,
                    entered: false,
                    checked: false,
                });
            }
            Err(e) => self
                .f
                .fail("giveaway.ends", format!("/giveaway start: {e}")),
        }
    }

    /// The giveaway bot's ending messages for giveaway `n`.
    fn announcements(&self, channel: &str, n: u64) -> usize {
        let tag = format!("#{n}");
        self.ledger
            .foreign
            .values()
            .filter(|m| m.channel == channel && m.content.contains(&tag))
            .filter(|m| m.content.contains("Congratulations") || m.content.contains("has ended"))
            .count()
    }

    pub fn tick_giveaway(&mut self, j: usize) {
        let Some(Job::Giveaway {
            number,
            channel,
            message,
            started,
            ends_at,
            entered,
            checked,
        }) = self.jobs.get(j).cloned()
        else {
            return;
        };
        if number.is_none() {
            // The card: a giveaway bot message with an Enter button `e:<n>`.
            let card = self.ledger.foreign.iter().find_map(|(id, m)| {
                if m.channel != channel || m.at < started {
                    return None;
                }
                let s = m.components.to_string();
                let at = s.find("\"e:")?;
                let n: String = s[at + 3..]
                    .chars()
                    .take_while(char::is_ascii_digit)
                    .collect();
                Some((id.clone(), n.parse::<u64>().ok()?))
            });
            if let Some((id, n)) = card
                && let Some(Job::Giveaway {
                    number, message, ..
                }) = self.jobs.get_mut(j)
            {
                *number = Some(n);
                *message = Some(id);
                self.event(format!("giveaway #{n}'s card is up; members enter"));
            } else if now_ms() > started + 180_000 && self.host_up {
                self.f.fail(
                    "giveaway.ends",
                    "the giveaway's card (with its Enter button) never showed".to_string(),
                );
                if let Some(Job::Giveaway {
                    checked, number, ..
                }) = self.jobs.get_mut(j)
                {
                    *checked = true;
                    *number = Some(0);
                }
            }
            return;
        }
        let n = number.unwrap_or_default();
        if !entered && let Some(msg) = message.clone() {
            for i in 1..self.cfg.clients.min(4) {
                let body =
                    json!({"type": 3, "data": {"message_id": msg, "custom_id": format!("e:{n}")}});
                let _ = self.members[i].send("interaction.create", body, Some(&channel), Tag::None);
            }
            if let Some(Job::Giveaway { entered, .. }) = self.jobs.get_mut(j) {
                *entered = true;
            }
        }
        if !checked && n > 0 && now_ms() > ends_at + 150_000 && self.host_up {
            let count = self.announcements(&channel, n);
            self.f.check("giveaway.ends", count == 1, || {
                format!(
                    "giveaway #{n} ended {count} times by {} s after its end (want exactly once)",
                    (now_ms() - ends_at) / 1000
                )
            });
            if let Some(Job::Giveaway { checked, .. }) = self.jobs.get_mut(j) {
                *checked = true;
            }
        }
    }

    /// At the end: every giveaway that is due ended exactly once (none twice since it was
    /// checked), and every one showed its card.
    pub fn final_giveaways(&mut self) {
        for j in self.jobs.clone() {
            let Job::Giveaway {
                number,
                channel,
                ends_at,
                started,
                ..
            } = j
            else {
                continue;
            };
            match number {
                Some(0) => {}
                Some(n) if now_ms() > ends_at + 30_000 => {
                    let count = self.announcements(&channel, n);
                    let late = (now_ms() - ends_at) / 1000;
                    self.f.check("giveaway.ends", count == 1, || format!("giveaway #{n}: ended {count} times by the end of the run ({late} s past its end)"));
                }
                Some(_) => self
                    .f
                    .notes
                    .push("a giveaway was still running at the end".into()),
                None => {
                    let ago = (now_ms() - started) / 1000;
                    self.f.check("giveaway.ends", ago < 60, || {
                        format!("a giveaway started {ago} s ago never showed its card")
                    });
                }
            }
        }
    }

    /// Bots' health: the operator's list says each runs, and each shows online.
    pub fn check_bots(&mut self) {
        if self.bots.installed.is_empty() || !self.host_up {
            return;
        }
        let community = self.community.to_b64();
        let listed = match self.host.bot(&["list", "--community", &community]) {
            Ok(v) => v,
            Err(e) => {
                self.f.fail("bot.health", format!("bot list: {e}"));
                return;
            }
        };
        let rows: Vec<Value> = listed["bots"]
            .as_array()
            .cloned()
            .or_else(|| listed.as_array().cloned())
            .unwrap_or_default();
        let online: std::collections::HashSet<String> =
            match self.call(0, "presence.list", json!({}), None, 60) {
                Ok(v) => v["presences"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|p| p["status"] != "offline")
                    .filter_map(|p| p["member_id"].as_str().map(str::to_owned))
                    .collect(),
                Err(e) => {
                    self.f.fail("bot.online", format!("presence.list: {e}"));
                    return;
                }
            };
        for b in self.bots.installed.clone() {
            let row = rows.iter().find(|r| r["bot_id"] == b.bot_id.as_str());
            let state = row.map(|r| r["state"].as_str().unwrap_or("?").to_owned());
            let running = row.is_some_and(|r| r["state"] == "enabled");
            self.f.check("bot.health", running, || {
                format!("{} is not running (state {state:?})", b.app_id)
            });
            if running {
                let on = online.contains(&b.member_id);
                self.f.check("bot.online", on, || {
                    format!(
                        "{} (member {}) runs but shows offline",
                        b.app_id, b.member_id
                    )
                });
            }
        }
    }

    /// Reads the recorder's counts (its store's SQLite file, read-only).
    pub fn read_recorder(&mut self) -> bool {
        let Some(rec) = self.bots.by_app(RECORDER).cloned() else {
            return false;
        };
        if self.bots.recorder_store.is_none() {
            // `bots/<id>/kv.db`; a search elsewhere would also find the copy a self-update keeps
            // in update/previous/backup/.
            let direct = self.host.dir.join("bots").join(&rec.bot_id).join("kv.db");
            self.bots.recorder_store = if direct.exists() {
                Some(direct)
            } else {
                find_store(&self.host.dir.join("bots"), &rec.bot_id)
            };
        }
        let Some(store) = self.bots.recorder_store.clone() else {
            return false;
        };
        // Opened read-write (only read): a read-only connection may miss what sits in the
        // running writer's WAL.
        let Ok(c) = rusqlite::Connection::open_with_flags(
            &store,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
        ) else {
            return false;
        };
        let Ok(mut st) = c.prepare("SELECT key, value FROM kv") else {
            return false;
        };
        let rows = st.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?))
        });
        let Ok(rows) = rows else { return false };
        let mut counts = BTreeMap::new();
        for (k, v) in rows.flatten() {
            let n = String::from_utf8_lossy(&v).parse::<u64>().unwrap_or(0);
            counts.insert(k, n);
        }
        self.bots.recorder_counts = counts;
        true
    }

    /// The recorder's verdicts: nothing twice, nothing posted while it ran missed.
    pub fn final_recorder(&mut self) {
        let Some(rec) = self.bots.by_app(RECORDER).cloned() else {
            return;
        };
        if !self.read_recorder() {
            self.f.fail(
                "soak.harness",
                format!(
                    "the recorder's store was not found under {}",
                    self.host.dir.display()
                ),
            );
            return;
        }
        let counts = self.bots.recorder_counts.clone();
        let mut twice = 0;
        for (k, n) in &counts {
            // `ready` comes once per start of the bot, by design.
            if *n > 1 && !k.starts_with("ready ") {
                twice += 1;
                let what = match k.split_whitespace().collect::<Vec<_>>().as_slice() {
                    ["mc", id] => self
                        .ledger
                        .by_id
                        .get(*id)
                        .map(|&m| {
                            let msg = &self.ledger.msgs[m];
                            format!(
                                "{:?} posted {} s into the run",
                                msg.content,
                                msg.sent_at.saturating_sub(self.log_start()) / 1000
                            )
                        })
                        .unwrap_or_default(),
                    _ => String::new(),
                };
                self.f.fail(
                    "bot.replay",
                    format!("the recorder got `{k}` {n} times {what}"),
                );
            }
        }
        let distinct = counts.len() as u64;
        self.f.passes("bot.replay", distinct.saturating_sub(twice));
        // Every message posted while it ran, by anyone, reached it once.
        let since = rec.at + 2_000;
        let mut missed = 0;
        let mut ok = 0;
        for m in self
            .ledger
            .msgs
            .iter()
            .filter(|m| m.id.is_some() && !m.refused && m.sent_at > since)
        {
            let id = m.id.as_ref().unwrap();
            if counts.contains_key(&format!("mc {id}")) {
                ok += 1;
            } else {
                missed += 1;
                if missed <= 20 {
                    let at = m.sent_at.saturating_sub(self.log_start()) / 1000;
                    self.f.fail("bot.missed", format!("the recorder never got message {id} ({:?}, posted {at} s into the run)", m.content));
                }
            }
        }
        if missed > 20 {
            self.f.fail(
                "bot.missed",
                format!("… {} more messages missed", missed - 20),
            );
        }
        self.f.passes("bot.missed", ok);
        self.f.stat("recorder", json!({"distinct_events": distinct, "repeated": twice, "messages_received": ok, "messages_missed": missed}));
    }

    /// The Welcome bot greeted each passer-by once.
    pub fn final_welcomes(&mut self) {
        let Some(ch) = self.bots.welcome_channel.clone() else {
            return;
        };
        let Some(bot) = self.bots.by_app("chat.zaun.welcome").cloned() else {
            return;
        };
        let since = bot.at;
        for m in self.members.clone_ids_of_passersby() {
            let (id, name, joined) = m;
            if joined < since || id.is_empty() {
                continue;
            }
            let n = self
                .ledger
                .foreign
                .values()
                .filter(|f| f.channel == ch && f.author == bot.member_id && f.content.contains(&id))
                .count();
            self.f.check("welcome.once", n == 1, || {
                format!("passer-by {name} ({id}) was welcomed {n} times")
            });
        }
    }
}

impl World {
    /// The bots' own log lines the host kept (host.db `bot_logs`, read with the host stopped),
    /// the recorder's excepted: crashes and disables fail `bot.health`; refusals and the rest are
    /// counted in the report, by bot and text.
    pub fn final_bot_logs(&mut self) {
        let Ok(c) = rusqlite::Connection::open_with_flags(
            self.host.dir.join("host.db"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        ) else {
            return;
        };
        let Ok(mut st) =
            c.prepare("SELECT bot_id, COALESCE(kind, ''), text FROM bot_logs ORDER BY seq")
        else {
            return;
        };
        let rows = st.query_map([], |r| {
            Ok((
                r.get::<_, Vec<u8>>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        });
        let Ok(rows) = rows else { return };
        let mut counts: BTreeMap<String, u64> = BTreeMap::new();
        let names: HashMap<String, String> = self
            .bots
            .installed
            .iter()
            .map(|b| (b.bot_id.clone(), b.app_id.clone()))
            .collect();
        for (bot, kind, text) in rows.flatten() {
            if text.starts_with("rec ") || kind == "restart" {
                continue;
            }
            let id = zaun_community_protocol::b64::encode(&bot);
            let app = names.get(&id).cloned().unwrap_or(id);
            if matches!(kind.as_str(), "crash" | "disabled") {
                self.f.fail("bot.health", format!("{app}: {kind}: {text}"));
            }
            // Ids and numbers vary; the text without them groups alike lines.
            let shape: String = text.chars().take(160).collect();
            *counts.entry(format!("{app} [{kind}] {shape}")).or_default() += 1;
        }
        let v: serde_json::Map<String, Value> =
            counts.into_iter().map(|(k, n)| (k, json!(n))).collect();
        self.f.stat(
            "bot log lines (kept by the host; the recorder's excepted)",
            Value::Object(v),
        );
    }
}

/// Helper on the client list.
pub trait Passersby {
    fn clone_ids_of_passersby(&self) -> Vec<(String, &'static str, u64)>;
}

impl Passersby for Vec<super::member::Member> {
    fn clone_ids_of_passersby(&self) -> Vec<(String, &'static str, u64)> {
        self.iter()
            .filter(|m| !m.core)
            .map(|m| {
                (
                    m.member_id.clone(),
                    m.name,
                    m.welcomes.first().copied().unwrap_or(0),
                )
            })
            .collect()
    }
}
