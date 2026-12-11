//! The hosted-bot bridge a [`Host`](super::Host) starts when `[bots] enabled`.

use std::sync::Arc;

use zaun_community_engine::clock::Clock;

use super::config::HostConfig;
use crate::prelude::*;
use crate::runtime::Pipeline;

/// The operator's settings for bot requests and voice playback's media URLs.
fn http_config(bots: &crate::config::BotsConfig) -> zaun_bot_runtime::HttpConfig {
    zaun_bot_runtime::HttpConfig {
        proxy: bots.http_proxy.clone(),
        timeout: std::time::Duration::from_secs(bots.http_timeout_secs),
        open_timeout: std::time::Duration::from_secs(bots.media_open_timeout_secs),
        ..zaun_bot_runtime::HttpConfig::default()
    }
}

/// Starts the hosted-bot bridge on the local link and asks the engine for its bots.
pub(super) fn start_bots(
    config: &HostConfig,
    pipeline: &Pipeline,
    clock: Arc<dyn Clock>,
    log: Logger,
) -> Result<Option<crate::bots::Bots>, HostError> {
    use crate::runtime::AdminJob;
    let (Some(link), Some(admin)) = (pipeline.local_link(), pipeline.admin()) else {
        return Ok(None);
    };
    let dir = config.data_dir.join("bots");
    let runtime = zaun_bot_runtime::RuntimeConfig {
        cache_dir: Some(dir.join("cache")),
        storage_dir: dir,
        http: http_config(&config.bots),
    };
    let crash_tx = admin.clone();
    let logs_tx = admin.clone();
    let setup = crate::bots::BotsSetup {
        link,
        runtime,
        host_key: config.host_key.public_key(),
        files: Arc::new(Files::new(&config.simplex_dir)),
        clock,
        voice_direct: config.bots.voice_direct,
        review_timeout_ms: config.bots.review_timeout_ms,
        crashed: Box::new(move |bot| drop(crash_tx.send(AdminJob::Crashed(bot)))),
        log_entries: crate::bots::log_sender(logs_tx),
        budgets: crate::bots::convert::BotBudgets {
            http_per_minute: config.bots.http_requests_per_minute,
            storage_writes_per_minute: config.bots.storage_writes_per_minute,
            boost_pct: config.limits.abuse.bot_boost_pct,
        },
    };
    let bots = crate::bots::Bots::start(setup, log)?;
    drop(admin.send(AdminJob::LoadHosted));
    Ok(Some(bots))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::http_config;
    use crate::config::BotsConfig;

    #[test]
    fn the_timeouts_reach_the_runtime_and_default_to_its_own() {
        let d = http_config(&BotsConfig::default());
        let r = zaun_bot_runtime::HttpConfig::default();
        assert_eq!((d.timeout, d.open_timeout), (r.timeout, r.open_timeout));
        assert_eq!(
            (d.timeout, d.body_max),
            (Duration::from_secs(10), r.body_max)
        );
        let c = http_config(&BotsConfig {
            http_timeout_secs: 45,
            media_open_timeout_secs: 30,
            http_proxy: Some("socks5h://127.0.0.1:9050".into()),
            ..BotsConfig::default()
        });
        assert_eq!(c.timeout, Duration::from_secs(45));
        assert_eq!(c.open_timeout, Duration::from_secs(30));
        assert_eq!(c.proxy.as_deref(), Some("socks5h://127.0.0.1:9050"));
    }
}
