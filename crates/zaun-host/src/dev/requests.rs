//! One input line of the dev protocol: what a member does (`say`, `command`, `click`,
//! `submit`) or what the developer does (`reload`, `config`, `commands`, `quit`), answered by
//! a `reply` line.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use serde_json::{Map, Value, json};
use zaun_community_protocol::command::object::{CommandOption, OptionType};

use super::options::{options, words};
use super::session::Session;
use super::setup::MEMBERS;

/// How long a command waits for a bot still starting to register.
const SLOW_START: Duration = Duration::from_secs(30);

fn failed(message: impl Into<String>) -> Value {
    json!({"code": "DEV", "message": message.into()})
}

impl Session<'_> {
    /// Handles one input line and writes its reply; `false` when it asks to quit.
    pub(super) fn request(&mut self, line: &str) -> bool {
        let line = line.trim();
        if line.is_empty() {
            return true;
        }
        let parsed: Result<Map<String, Value>, _> = serde_json::from_str(line);
        let Ok(mut req) = parsed else {
            let e = failed("not a JSON object");
            self.emit(&json!({"reply": {"to": null, "ok": false, "error": e}}));
            return true;
        };
        let id = req.remove("id");
        let Some((key, arg)) = req.into_iter().next() else {
            return true;
        };
        let result = match key.as_str() {
            "say" => self.say(&arg),
            "command" => self.command(&arg),
            "click" => self.click(&arg),
            "submit" => self.submit(&arg),
            "reload" => {
                let path = arg.as_str().or_else(|| arg["path"].as_str());
                path.map_or_else(
                    || Err(failed("reload needs a path")),
                    |p| self.reload(Path::new(p)),
                )
            }
            "config" => self.config(&arg),
            "commands" => self
                .who(&arg)
                .and_then(|w| self.call(w, "command.list", None, &json!({}))),
            "quit" => return false,
            other => Err(failed(format!("unknown request {other:?}"))),
        };
        let mut reply = match result {
            Ok(r) => json!({"to": key, "ok": true, "result": r}),
            Err(e) => json!({"to": key, "ok": false, "error": e}),
        };
        if let Some(id) = id {
            reply["id"] = id;
        }
        self.emit(&json!({ "reply": reply }));
        true
    }

    /// The member `arg.as` names (default "you").
    fn who(&self, arg: &Value) -> Result<usize, Value> {
        let name = arg["as"].as_str().unwrap_or(MEMBERS[0]);
        MEMBERS
            .iter()
            .position(|m| *m == name)
            .ok_or_else(|| failed(format!("no member {name:?}: there is you and tester")))
    }

    /// The channel `arg.channel` names (default `#general`).
    fn channel(&self, arg: &Value) -> Result<String, Value> {
        let name = arg["channel"].as_str().unwrap_or("general");
        self.channel_id(name)
            .ok_or_else(|| failed(format!("no channel {name}")))
    }

    fn say(&mut self, arg: &Value) -> Result<Value, Value> {
        let text = arg["text"]
            .as_str()
            .ok_or_else(|| failed("say needs text"))?;
        let channel = self.channel(arg)?;
        let mut body = json!({"content": text});
        if let Some(r) = arg.get("reply_to") {
            body["reply_to"] = r.clone();
        }
        let who = self.who(arg)?;
        self.call(who, "message.send", Some(&channel), &body)
    }

    fn command(&mut self, arg: &Value) -> Result<Value, Value> {
        let who = self.who(arg)?;
        let channel = self.channel(arg)?;
        let name = arg["name"]
            .as_str()
            .ok_or_else(|| failed("command needs a name"))?;
        let name = name.trim_start_matches('/');
        let mut commands = self.commands(who)?;
        let found = |list: &[Value]| {
            list.iter()
                .find(|c| c["name"] == name && c["type"].as_u64().unwrap_or(1) == 1)
                .cloned()
        };
        // A bot that has not registered since it was loaded may still be compiling (a
        // JavaScript one takes seconds): wait for it once.
        if found(&commands).is_none() && self.registrations <= self.load_mark {
            let mark = self.load_mark;
            self.pump_until(|s| s.registrations > mark, SLOW_START);
            commands = self.commands(who)?;
        }
        let def = found(&commands).ok_or_else(|| failed(format!("no command /{name}")))?;
        let opts = match arg.get("options") {
            Some(o) => o.clone(),
            None => {
                let defs: Vec<CommandOption> =
                    serde_json::from_value(def["options"].clone()).unwrap_or_default();
                let args = words(arg["args"].as_str().unwrap_or_default());
                let resolve = |kind, word: &str| match kind {
                    OptionType::Channel => self.channel_id(word),
                    _ => self.member_id(word),
                };
                let opts = options(&defs, &args, &resolve).map_err(failed)?;
                serde_json::to_value(opts).map_err(|e| failed(e.to_string()))?
            }
        };
        let data = json!({"command_id": def["command_id"], "options": opts});
        self.interact(who, &channel, json!({"type": 2, "data": data}))
    }

    /// The slash commands member `who` sees.
    fn commands(&mut self, who: usize) -> Result<Vec<Value>, Value> {
        let list = self.call(who, "command.list", None, &json!({}))?;
        Ok(list["commands"].as_array().cloned().unwrap_or_default())
    }

    fn click(&mut self, arg: &Value) -> Result<Value, Value> {
        let message = arg["message_id"]
            .as_str()
            .ok_or_else(|| failed("click needs message_id"))?;
        let channel = match self.message_channels.get(message) {
            Some(ch) => ch.clone(),
            None => self.channel(arg)?,
        };
        let custom_id = arg["custom_id"]
            .as_str()
            .ok_or_else(|| failed("click needs custom_id"))?;
        let values = arg.get("values").cloned().unwrap_or_else(|| json!([]));
        let data = json!({"message_id": message, "custom_id": custom_id, "values": values});
        let who = self.who(arg)?;
        self.interact(who, &channel, json!({"type": 3, "data": data}))
    }

    fn submit(&mut self, arg: &Value) -> Result<Value, Value> {
        let modal = arg["modal_id"]
            .as_str()
            .ok_or_else(|| failed("submit needs modal_id"))?;
        let channel = match self.interaction_channels.get(modal) {
            Some(ch) => ch.clone(),
            None => self.channel(arg)?,
        };
        let fields = arg["fields"].as_object().cloned().unwrap_or_default();
        let inputs: Vec<Value> = fields
            .into_iter()
            .map(|(k, v)| json!({"custom_id": k, "value": v.as_str().map_or_else(|| v.to_string(), str::to_owned)}))
            .collect();
        let data = json!({"modal_id": modal, "custom_id": arg["custom_id"], "components": inputs});
        let who = self.who(arg)?;
        self.interact(who, &channel, json!({"type": 5, "data": data}))
    }

    /// `interaction.create` in `channel`, remembering where the interaction was made.
    fn interact(&mut self, who: usize, channel: &str, body: Value) -> Result<Value, Value> {
        let created = self.call(who, "interaction.create", Some(channel), &body)?;
        if let Some(i) = created["interaction_id"].as_str() {
            self.interaction_channels
                .insert(i.to_owned(), channel.to_owned());
        }
        Ok(created)
    }

    fn config(&mut self, arg: &Value) -> Result<Value, Value> {
        let set: BTreeMap<String, String> = arg
            .as_object()
            .ok_or_else(|| failed("config takes an object of key: value"))?
            .iter()
            .map(|(k, v)| {
                (
                    k.clone(),
                    v.as_str().map_or_else(|| v.to_string(), str::to_owned),
                )
            })
            .collect();
        self.configure(set)
    }
}
