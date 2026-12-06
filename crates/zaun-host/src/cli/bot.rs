//! `zaun-host bot …`: asks the running host over its control socket and prints the answer.

use std::io::BufRead;
use std::time::Duration;

use serde_json::Value;

use crate::config::FileConfig;
use crate::control::{BotRequest, Find, PackageArg, grants, refusal, request};
use crate::error::HostError;

/// How often `logs --follow` asks for new lines.
const FOLLOW_EVERY: Duration = Duration::from_secs(1);

/// Runs one `bot` subcommand against the host configured by `config`.
pub(super) fn bot(
    config: &FileConfig,
    req: BotRequest,
    yes: bool,
    follow: bool,
) -> Result<(), HostError> {
    let socket = config.layout().control_socket();
    let mut req = req;
    if let BotRequest::Install { source, find, .. } = &mut req
        && !yes
    {
        // A version the operator named may be yanked: inspect shows it, the prompt asks.
        let named = matches!(
            PackageArg::parse(source),
            PackageArg::App {
                version: Some(_),
                ..
            }
        );
        let look = Find {
            yank_confirmed: named,
            ..find.clone()
        };
        let inspected = answered(request(
            &socket,
            &BotRequest::Inspect {
                source: source.clone(),
                find: look,
            },
        )?)?;
        describe(&inspected);
        if let Some(why) = inspected.get("yanked").and_then(Value::as_str) {
            say!("This version was yanked by its registry: {why}");
            if !confirm("Install the yanked version anyway? [y/N] ") {
                return Err(HostError::Invalid("not installed"));
            }
            find.yank_confirmed = true;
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

/// Prints what an inspected package is and asks for.
fn describe(inspected: &Value) {
    let text = |k: &str| inspected.get(k).and_then(Value::as_str);
    if let (Some(r), Some(v)) = (text("registry"), text("version")) {
        let mark = match text("mark") {
            Some("official") => " (Official)",
            Some("community") => " (Community)",
            _ => "",
        };
        say!("From registry \"{r}\"{mark}, version {v}.");
    }
    if let Some(sha3) = text("sha3_hex") {
        say!("SHA3-256 {sha3}");
    }
    for a in inspected
        .get("advisories")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        say!("Advisory: {a}");
    }
    let manifest = inspected.get("manifest").cloned().unwrap_or(Value::Null);
    say!("This bot asks for:");
    for line in grants::describe(&manifest) {
        say!("  {line}");
    }
}

/// The answer, or the host's refusal as an error.
fn answered(answer: Value) -> Result<Value, HostError> {
    match refusal(&answer) {
        Some(why) => Err(HostError::Control(why.to_owned())),
        None => Ok(answer),
    }
}

/// `bot config`'s request with each `--value-file KEY=FILE` read into a `KEY=VALUE` setting:
/// at most [`BOT_CONFIG_VALUE_MAX`] bytes of UTF-8, one trailing newline dropped, `-` read from
/// stdin.
///
/// [`BOT_CONFIG_VALUE_MAX`]: zaun_community_protocol::limits::BOT_CONFIG_VALUE_MAX
pub(super) fn with_value_files(
    mut req: BotRequest,
    files: &[(String, std::path::PathBuf)],
) -> Result<BotRequest, HostError> {
    use std::io::Read as _;
    let BotRequest::Config { set, .. } = &mut req else {
        return Ok(req);
    };
    let max = zaun_community_protocol::limits::BOT_CONFIG_VALUE_MAX;
    for (key, path) in files {
        let io = |source| HostError::Io {
            path: path.clone(),
            source,
        };
        let mut bytes = zeroize::Zeroizing::new(Vec::with_capacity(max + 3));
        let limit = (max + 2) as u64;
        if path.as_os_str() == "-" {
            std::io::stdin().lock().take(limit).read_to_end(&mut bytes)
        } else {
            std::fs::File::open(path)
                .map_err(io)?
                .take(limit)
                .read_to_end(&mut bytes)
        }
        .map_err(io)?;
        let text = std::str::from_utf8(&bytes)
            .map_err(|_| HostError::Invalid("a --value-file is not UTF-8 text"))?;
        let text = text.strip_suffix('\n').unwrap_or(text);
        let text = text.strip_suffix('\r').unwrap_or(text);
        if text.len() > max {
            return Err(HostError::Invalid(
                "a --value-file holds more than 4096 bytes",
            ));
        }
        set.push(format!("{key}={text}"));
    }
    Ok(req)
}

/// Asks `prompt` and reads a yes.
pub(super) fn confirm(prompt: &str) -> bool {
    use std::io::Write as _;
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(prompt.as_bytes());
    let _ = out.flush();
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line).is_ok() && matches!(line.trim(), "y" | "Y" | "yes")
}
