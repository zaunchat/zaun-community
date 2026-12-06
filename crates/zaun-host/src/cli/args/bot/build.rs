//! A `bot` subcommand's options, checked and turned into its [`BotRequest`].

use super::parse::BotOpts;
use super::values::source_path;
use crate::cli::args::command::{ArgError, Command, ConfigSource, err};
use crate::control::BotRequest;

impl BotOpts {
    fn community(&mut self, sub: &str) -> Result<String, ArgError> {
        self.community
            .take()
            .ok_or_else(|| ArgError(format!("bot {sub} needs --community ID")))
    }

    fn one(&mut self, sub: &str, what: &str) -> Result<String, ArgError> {
        match self.positional.len() {
            1 => Ok(self.positional.remove(0)),
            _ => err(format!("bot {sub} takes one {what}")),
        }
    }

    pub(super) fn build(mut self, sub: &str) -> Result<Command, ArgError> {
        let bot = |o: &mut Self| -> Result<(String, String), ArgError> {
            Ok((o.community(sub)?, o.one(sub, "BOT")?))
        };
        let request = match sub {
            "install" => {
                if self.grant_all && self.grant.is_some() {
                    return err("give --grant or --grant-all, not both");
                }
                let community = self.community(sub)?;
                let source = source_path(self.one(sub, "FILE or https:// URL")?);
                // `None` grants everything the manifest asks for (within `[bots]`): with
                // --grant-all, or after the operator read the request and said yes. --yes
                // skips that reading, so on its own it grants nothing; `bot grant` adds more.
                let grant = match (self.grant.take(), self.grant_all, self.yes) {
                    (Some(names), _, _) => Some(names),
                    (None, true, _) | (None, false, false) => None,
                    (None, false, true) => Some(Vec::new()),
                };
                BotRequest::Install {
                    community,
                    source,
                    grant,
                }
            }
            "list" => BotRequest::List {
                community: self.community.take(),
            },
            "info" => {
                let (community, bot) = bot(&mut self)?;
                BotRequest::Info { community, bot }
            }
            "update" => {
                let community = self.community(sub)?;
                let mut pos = std::mem::take(&mut self.positional).into_iter();
                let (bot, source) = (pos.next(), pos.next());
                if pos.next().is_some() || self.all == bot.is_some() {
                    return err("bot update takes BOT [FILE|URL], or --all");
                }
                BotRequest::Update {
                    community,
                    bot,
                    source: source.map(source_path),
                }
            }
            "grant" => {
                let (community, bot) = bot(&mut self)?;
                if self.permissions.is_none() && self.capabilities.is_empty() {
                    return err("bot grant needs --permissions and/or --capabilities");
                }
                let (permissions, capabilities) = (
                    self.permissions.take(),
                    std::mem::take(&mut self.capabilities),
                );
                BotRequest::Grant {
                    community,
                    bot,
                    permissions,
                    capabilities,
                }
            }
            "config" => {
                let (community, bot) = bot(&mut self)?;
                if self
                    .value_files
                    .iter()
                    .filter(|(_, f)| f.as_os_str() == "-")
                    .count()
                    > 1
                {
                    return err("only one --value-file can read stdin");
                }
                BotRequest::Config {
                    community,
                    bot,
                    set: std::mem::take(&mut self.set),
                    unset: std::mem::take(&mut self.unset),
                }
            }
            "enable" | "disable" | "remove" | "logs" => {
                let (community, bot) = bot(&mut self)?;
                match sub {
                    "enable" => BotRequest::Enable { community, bot },
                    "disable" => BotRequest::Disable { community, bot },
                    "remove" => BotRequest::Remove { community, bot },
                    _ => BotRequest::Logs {
                        community,
                        bot,
                        after: None,
                    },
                }
            }
            other => return err(format!("unknown bot subcommand {other:?}")),
        };
        if !self.positional.is_empty() {
            return err(format!("bot {sub}: unexpected {:?}", self.positional[0]));
        }
        let source = match (self.config, self.data_dir) {
            (Some(_), Some(_)) => return err("give --config or --data-dir, not both"),
            (Some(f), None) => ConfigSource::File(f),
            (None, Some(d)) => ConfigSource::DataDir(d),
            (None, None) => ConfigSource::Default,
        };
        if !self.value_files.is_empty() && !matches!(request, BotRequest::Config { .. }) {
            return err("--value-file is for bot config");
        }
        Ok(Command::Bot {
            source,
            request,
            yes: self.yes,
            follow: self.follow,
            value_files: self.value_files,
        })
    }
}
