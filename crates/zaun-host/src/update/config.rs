//! `[update]` (ADR-0021 §3): whether and how the host updates itself.

use serde::Deserialize;

use super::version::Channel;
use crate::config::ConfigError;

/// What the host does about new releases.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Never asks.
    Off,
    /// Checks, and logs (and `doctor` shows) a newer release (the default).
    #[default]
    Notify,
    /// Checks, and applies a newer release in the window.
    Auto,
}

impl Mode {
    /// As the config spells it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Notify => "notify",
            Self::Auto => "auto",
        }
    }
}

/// When (UTC) an automatic update may restart the host: `HH:MM-HH:MM`, crossing midnight when
/// the end is before the start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    /// Minutes after midnight, UTC, inclusive.
    pub start: u32,
    /// Minutes after midnight, UTC, exclusive.
    pub end: u32,
}

impl Window {
    /// Parses `HH:MM-HH:MM`.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        let (a, b) = s.split_once('-')?;
        let minute = |t: &str| {
            let (h, m) = t.trim().split_once(':')?;
            let ok = |x: &str| x.len() == 2 && x.bytes().all(|c| c.is_ascii_digit());
            if !ok(h) || !ok(m) {
                return None;
            }
            let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
            (h < 24 && m < 60).then_some(h * 60 + m)
        };
        let (start, end) = (minute(a)?, minute(b)?);
        (start != end).then_some(Self { start, end })
    }

    /// Whether the Unix time `ms` falls inside.
    #[must_use]
    pub fn contains(&self, ms: u64) -> bool {
        let minute = u32::try_from((ms / 60_000) % 1440).unwrap_or(0);
        if self.start < self.end {
            (self.start..self.end).contains(&minute)
        } else {
            minute >= self.start || minute < self.end
        }
    }
}

/// `[update]`, checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateConfig {
    /// off, notify (default) or auto.
    pub mode: Mode,
    /// stable (default) or dev.
    pub channel: Channel,
    /// Hours between checks (1–168, default 12).
    pub check_hours: u32,
    /// When an automatic update may restart the host; `None`: any time.
    pub window: Option<Window>,
    /// Seconds the new binary has to become healthy before it is rolled back (30–3600,
    /// default 120).
    pub health_secs: u32,
    /// A mirror's `release.json` instead of GitHub (https).
    pub url: Option<String>,
    /// A proxy for update requests (`socks5h://` or `http://`, no credentials); else
    /// `HTTPS_PROXY`/`ALL_PROXY`.
    pub http_proxy: Option<String>,
}

impl Default for UpdateConfig {
    fn default() -> Self {
        Self {
            mode: Mode::default(),
            channel: Channel::default(),
            check_hours: 12,
            window: None,
            health_secs: 120,
            url: None,
            http_proxy: None,
        }
    }
}

/// `[update]` as written.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(crate) struct RawUpdate {
    mode: Mode,
    channel: Channel,
    check_hours: u32,
    window: String,
    health_secs: u32,
    url: String,
    http_proxy: String,
}

impl Default for RawUpdate {
    fn default() -> Self {
        let d = UpdateConfig::default();
        Self {
            mode: d.mode,
            channel: d.channel,
            check_hours: d.check_hours,
            window: String::new(),
            health_secs: d.health_secs,
            url: String::new(),
            http_proxy: String::new(),
        }
    }
}

fn valid_proxy(url: &str) -> bool {
    let Some(rest) = ["socks5h://", "http://"]
        .iter()
        .find_map(|s| url.strip_prefix(s))
    else {
        return false;
    };
    let authority = rest.strip_suffix('/').unwrap_or(rest);
    !authority.is_empty()
        && !authority.contains(['@', '/', '?', '#'])
        && authority.bytes().all(|b| b.is_ascii_graphic())
}

impl RawUpdate {
    pub(crate) fn check(self) -> Result<UpdateConfig, ConfigError> {
        if !(1..=168).contains(&self.check_hours) {
            return Err(ConfigError::Range("update.check_hours", "1..=168"));
        }
        if !(30..=3600).contains(&self.health_secs) {
            return Err(ConfigError::Range("update.health_secs", "30..=3600"));
        }
        let window = match self.window.trim() {
            "" => None,
            w => Some(Window::parse(w).ok_or(ConfigError::Update(
                "update.window must be HH:MM-HH:MM (UTC), like 03:00-05:00",
            ))?),
        };
        let url = match self.url.trim() {
            "" => None,
            u if u.starts_with("https://") && u.len() > 8 && !u.contains(['@', ' ']) => {
                Some(u.to_owned())
            }
            _ => {
                return Err(ConfigError::Update(
                    "update.url must be an https:// URL of a release.json, without credentials",
                ));
            }
        };
        let http_proxy = match self.http_proxy.trim() {
            "" => None,
            p if valid_proxy(p) => Some(p.to_owned()),
            _ => {
                return Err(ConfigError::Update(
                    "update.http_proxy must be socks5h://host:port or http://host:port, without credentials",
                ));
            }
        };
        Ok(UpdateConfig {
            mode: self.mode,
            channel: self.channel,
            check_hours: self.check_hours,
            window,
            health_secs: self.health_secs,
            url,
            http_proxy,
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::config::FileConfig;

    #[test]
    fn update_defaults_to_notify_on_stable_and_is_checked() {
        let base = "data_dir = \"/d\"\n";
        assert_eq!(
            FileConfig::parse(base).unwrap().update,
            UpdateConfig::default()
        );
        let text = format!(
            "{base}[update]\nmode = \"auto\"\nchannel = \"dev\"\ncheck_hours = 6\n\
             window = \"23:30-01:00\"\nhealth_secs = 60\nurl = \"https://m.example/release.json\"\n\
             http_proxy = \"socks5h://127.0.0.1:9050\"\n"
        );
        let u = FileConfig::parse(&text).unwrap().update;
        assert_eq!(
            (u.mode, u.channel, u.check_hours),
            (Mode::Auto, Channel::Dev, 6)
        );
        assert_eq!(
            u.window,
            Some(Window {
                start: 1410,
                end: 60
            })
        );
        assert_eq!(u.url.as_deref(), Some("https://m.example/release.json"));
        for bad in [
            "mode = \"always\"",
            "channel = \"beta\"",
            "check_hours = 0",
            "check_hours = 169",
            "health_secs = 5",
            "window = \"3-5\"",
            "window = \"03:00-03:00\"",
            "window = \"24:00-01:00\"",
            "url = \"http://m.example/release.json\"",
            "url = \"https://user:pw@m.example/r.json\"",
            "http_proxy = \"socks5://127.0.0.1:9050\"",
            "http_proxy = \"http://u:p@proxy:3128\"",
            "unknown = 1",
        ] {
            let text = format!("{base}[update]\n{bad}\n");
            assert!(FileConfig::parse(&text).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_window_may_cross_midnight() {
        let at = |h: u64, m: u64| (h * 60 + m) * 60_000 + 86_400_000 * 20_000;
        let night = Window::parse("03:00-05:00").unwrap();
        assert!(night.contains(at(3, 0)) && night.contains(at(4, 59)));
        assert!(!night.contains(at(5, 0)) && !night.contains(at(2, 59)));
        let late = Window::parse("23:30-01:00").unwrap();
        assert!(late.contains(at(23, 45)) && late.contains(at(0, 30)));
        assert!(!late.contains(at(1, 0)) && !late.contains(at(12, 0)));
    }
}
