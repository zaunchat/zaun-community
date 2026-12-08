//! AutoMod rule commands (specification §8.17): `automod.rules.list`, `.create`, `.update`
//! and `.delete`, each needing `MANAGE_COMMUNITY`. The host checks rules itself, before any
//! review bot (§8.13 "Review").

use crate::prelude::*;

use crate::command::object::{
    AutomodAction, AutomodRule, AutomodTrigger, check_actions, check_exempt_channels,
    check_exempt_roles, check_name,
};
use crate::ids::AutomodRuleId;

/// `automod.rules.list`: every rule of the community, in creation order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct List {}

impl Validate for List {
    fn validate(&self) -> Result<(), BodyError> {
        Ok(())
    }
}

/// `automod.rules.list` response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rules {
    /// At most 10.
    pub rules: Vec<AutomodRule>,
}

const fn enabled_default() -> bool {
    true
}

/// `automod.rules.create`. The response is the new rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Create {
    /// 1–100 scalars.
    pub name: String,
    /// Default `true`.
    #[serde(default = "enabled_default")]
    pub enabled: bool,
    /// What it looks for.
    pub trigger: AutomodTrigger,
    /// 1–3 actions, each kind at most once.
    pub actions: Vec<AutomodAction>,
    /// Roles whose holders are not checked.
    #[serde(default)]
    pub exempt_roles: Vec<RoleId>,
    /// Channels and categories not checked.
    #[serde(default)]
    pub exempt_channels: Vec<ChannelId>,
}

impl Validate for Create {
    fn validate(&self) -> Result<(), BodyError> {
        check_name(&self.name)?;
        self.trigger.validate()?;
        check_actions(&self.actions)?;
        check_exempt_roles(&self.exempt_roles)?;
        check_exempt_channels(&self.exempt_channels)
    }
}

/// `automod.rules.update`: any of the fields; none may be `null`. A trigger keeps its kind
/// (`t`). The response is the rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Update {
    /// The rule.
    pub rule_id: AutomodRuleId,
    /// New name.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub name: Patch<String>,
    /// Enables or disables it.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub enabled: Patch<bool>,
    /// New settings, of the same kind.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub trigger: Patch<AutomodTrigger>,
    /// New actions.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub actions: Patch<Vec<AutomodAction>>,
    /// New exempt roles.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub exempt_roles: Patch<Vec<RoleId>>,
    /// New exempt channels.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub exempt_channels: Patch<Vec<ChannelId>>,
}

impl Validate for Update {
    fn validate(&self) -> Result<(), BodyError> {
        if self.name.is_keep()
            && self.enabled.is_keep()
            && self.trigger.is_keep()
            && self.actions.is_keep()
            && self.exempt_roles.is_keep()
            && self.exempt_channels.is_keep()
        {
            return Err(BodyError::bad("body", "no field to update"));
        }
        check::not_null("name", &self.name)?;
        check::not_null("enabled", &self.enabled)?;
        check::not_null("trigger", &self.trigger)?;
        check::not_null("actions", &self.actions)?;
        check::not_null("exempt_roles", &self.exempt_roles)?;
        check::not_null("exempt_channels", &self.exempt_channels)?;
        if let Some(name) = check::set(&self.name) {
            check_name(name)?;
        }
        if let Some(trigger) = check::set(&self.trigger) {
            trigger.validate()?;
        }
        if let Some(actions) = check::set(&self.actions) {
            check_actions(actions)?;
        }
        if let Some(roles) = check::set(&self.exempt_roles) {
            check_exempt_roles(roles)?;
        }
        if let Some(channels) = check::set(&self.exempt_channels) {
            check_exempt_channels(channels)?;
        }
        Ok(())
    }
}

/// `automod.rules.delete`. The response is `{}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Delete {
    /// The rule.
    pub rule_id: AutomodRuleId,
}

impl Validate for Delete {
    fn validate(&self) -> Result<(), BodyError> {
        Ok(())
    }
}
