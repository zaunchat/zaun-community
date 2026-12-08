//! The hosted-bot bridge a [`Host`](super::Host) starts when `[bots] enabled`.

use std::sync::Arc;

use zaun_community_engine::clock::Clock;

use super::config::HostConfig;
use crate::prelude::*;
use crate::runtime::Pipeline;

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
        http: zaun_bot_runtime::HttpConfig {
            proxy: config.bots.http_proxy.clone(),
            ..zaun_bot_runtime::HttpConfig::default()
        },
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
        log_entries: Box::new(
            move |lines| match logs_tx.try_send(AdminJob::BotLogs(lines)) {
                Ok(()) => Ok(()),
                Err(e) => match e.into_inner() {
                    AdminJob::BotLogs(lines) => Err(lines),
                    _ => Ok(()),
                },
            },
        ),
    };
    let bots = crate::bots::Bots::start(setup, log)?;
    drop(admin.send(AdminJob::LoadHosted));
    Ok(Some(bots))
}
