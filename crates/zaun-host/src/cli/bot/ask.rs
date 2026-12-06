//! One `bot` request to the running host, its answer printed; `install` asks first.

use std::io::BufRead;
use std::time::Duration;

use serde_json::Value;

use crate::cli::say::say;
use crate::config::FileConfig;
use crate::control::{BotRequest, grants, refusal, request};
use crate::error::HostError;

/// How often `logs --follow` asks for new lines.
const FOLLOW_EVERY: Duration = Duration::from_secs(1);

/// Runs one `bot` subcommand against the host configured by `config`.
pub(in crate::cli) fn bot(
    config: &FileConfig,
    req: BotRequest,
    yes: bool,
    follow: bool,
) -> Result<(), HostError> {
    let socket = config.layout().control_socket();
    if let BotRequest::Install { source, .. } = &req
        && !yes
    {
        let inspected = answered(request(
            &socket,
            &BotRequest::Inspect {
                source: source.clone(),
            },
        )?)?;
        let manifest = inspected.get("manifest").cloned().unwrap_or(Value::Null);
        say!("This bot asks for:");
        for line in grants::describe(&manifest) {
            say!("  {line}");
        }
        if !confirm("Install it? [y/N] ") {
            return Err(HostError::Invalid("not installed"));
        }
    }
    if let (BotRequest::Logs { community, bot, .. }, true) = (&req, follow) {
        let mut after = None;
        loop {
            let ask = BotRequest::Logs {
                community: community.clone(),
                bot: bot.clone(),
                after,
            };
            let page = answered(request(&socket, &ask)?)?;
            for line in page
                .get("lines")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                say!("{}", line.as_str().unwrap_or_default());
            }
            after = page.get("next").and_then(Value::as_u64).or(after);
            std::thread::sleep(FOLLOW_EVERY);
        }
    }
    let answer = answered(request(&socket, &req)?)?;
    if let (BotRequest::Logs { .. }, Some(lines)) =
        (&req, answer.get("lines").and_then(Value::as_array))
    {
        for line in lines {
            say!("{}", line.as_str().unwrap_or_default());
        }
        return Ok(());
    }
    say!(
        "{}",
        serde_json::to_string_pretty(&answer).unwrap_or_default()
    );
    Ok(())
}

/// The answer, or the host's refusal as an error.
fn answered(answer: Value) -> Result<Value, HostError> {
    match refusal(&answer) {
        Some(why) => Err(HostError::Control(why.to_owned())),
        None => Ok(answer),
    }
}

fn confirm(prompt: &str) -> bool {
    use std::io::Write as _;
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(prompt.as_bytes());
    let _ = out.flush();
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line).is_ok() && matches!(line.trim(), "y" | "Y" | "yes")
}
