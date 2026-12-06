//! `bot grant`: a bot's new permissions and capabilities.

use serde_json::{Value, json};
use zaun_community_engine::OperatorBotOp;
use zaun_community_protocol::command::object::Grants;
use zaun_community_protocol::ids::{BotId, CommunityId};

use super::engine::{EngineBotControl, refuse};
use super::names;

impl EngineBotControl {
    pub(super) fn grant(
        &self,
        c: CommunityId,
        bot: BotId,
        permissions: Option<&str>,
        caps: &[String],
    ) -> Value {
        let card = self.run(c, OperatorBotOp::Info(bot));
        if card.get("error").is_some() {
            return card;
        }
        let current: Grants = match serde_json::from_value(json!({
            "permissions": card.get("permissions"), "capabilities": card.get("capabilities")
        })) {
            Ok(g) => g,
            Err(e) => return refuse(e),
        };
        let permissions = match permissions {
            Some(p) => match p.parse::<u64>() {
                Ok(bits) => zaun_community_protocol::bits::Permissions::from_bits_retain(bits),
                Err(_) => return refuse("permissions is a decimal number"),
            },
            None => current.permissions,
        };
        let capabilities = if caps.is_empty() {
            current.capabilities
        } else {
            match names::capabilities(caps) {
                Ok(c) => c,
                Err(e) => return refuse(e),
            }
        };
        self.run(
            c,
            OperatorBotOp::Grant {
                bot,
                grants: Grants {
                    permissions,
                    capabilities,
                },
            },
        )
    }
}
