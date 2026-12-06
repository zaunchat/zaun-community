//! `bot config --value-file`: setting values read from files or stdin.

use crate::control::BotRequest;
use crate::error::HostError;

/// `bot config`'s request with each `--value-file KEY=FILE` read into a `KEY=VALUE` setting:
/// at most [`BOT_CONFIG_VALUE_MAX`] bytes of UTF-8, one trailing newline dropped, `-` read from
/// stdin.
///
/// [`BOT_CONFIG_VALUE_MAX`]: zaun_community_protocol::limits::BOT_CONFIG_VALUE_MAX
pub(in crate::cli) fn with_value_files(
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
