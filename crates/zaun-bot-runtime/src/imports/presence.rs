//! `zaun:bot/presence` → `signal.presence` and `member.status.set` (§10.5, §8.3). The host
//! bridge coalesces presence to one change per 3 s, keeping the latest.

use serde_json::{Map, Value, json};

use crate::bindings::zaun::bot::presence::{Host, Status};
use crate::bindings::zaun::bot::types::{Activity, ActivityType, HostError};
use crate::state::State;

fn status(s: Status) -> &'static str {
    match s {
        Status::Online => "online",
        Status::Idle => "idle",
        Status::Dnd => "dnd",
        Status::Invisible => "invisible",
    }
}

fn kind(k: ActivityType) -> &'static str {
    match k {
        ActivityType::Playing => "playing",
        ActivityType::Streaming => "streaming",
        ActivityType::Listening => "listening",
        ActivityType::Watching => "watching",
        ActivityType::Competing => "competing",
        ActivityType::Custom => "custom",
    }
}

/// The wire form of an activity (§10.5).
pub(crate) fn activity(a: &Activity) -> Value {
    let mut o = Map::new();
    o.insert("type".into(), kind(a.kind).into());
    o.insert("name".into(), a.name.clone().into());
    let opt = [
        ("details", a.details.clone().map(Value::from)),
        ("state", a.state.clone().map(Value::from)),
        ("url", a.url.clone().map(Value::from)),
        ("started_at", a.started_at.map(Value::from)),
        ("emoji", a.emoji.clone().map(Value::from)),
    ];
    o.extend(
        opt.into_iter()
            .filter_map(|(k, v)| v.map(|v| (k.to_owned(), v))),
    );
    Value::Object(o)
}

impl Host for State {
    fn set(&mut self, s: Status, a: Option<Activity>) {
        let mut body = json!({ "status": { "t": status(s) } });
        if let Some(a) = a {
            body["activity"] = activity(&a);
        }
        // A signal has no answer; the bridge sends the latest one when the 3 s window allows.
        drop(State::send(self, "signal.presence", None, &body));
    }

    fn set_status_text(
        &mut self,
        text: Option<String>,
        emoji: Option<String>,
        expires_at: Option<u64>,
    ) -> Result<(), HostError> {
        let mut body = Map::new();
        let fields = [
            ("text", text.map(Value::from)),
            ("emoji", emoji.map(Value::from)),
            ("expires_at", expires_at.map(Value::from)),
        ];
        body.extend(
            fields
                .into_iter()
                .filter_map(|(k, v)| v.map(|v| (k.to_owned(), v))),
        );
        State::send(self, "member.status.set", None, &Value::Object(body)).map(drop)
    }
}

/// An activity from its wire form (§10.5); `None` for a malformed one.
pub(crate) fn activity_in(v: &Value) -> Option<Activity> {
    let kind = match v.get("type")?.as_str()? {
        "playing" => ActivityType::Playing,
        "streaming" => ActivityType::Streaming,
        "listening" => ActivityType::Listening,
        "watching" => ActivityType::Watching,
        "competing" => ActivityType::Competing,
        "custom" => ActivityType::Custom,
        _ => return None,
    };
    let text = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_owned);
    Some(Activity {
        kind,
        name: text("name")?,
        details: text("details"),
        state: text("state"),
        url: text("url"),
        started_at: v.get("started_at").and_then(Value::as_u64),
        emoji: text("emoji"),
    })
}
