//! `community_creation` and `creation_allow_list`: who may create communities on this host.

use serde::Deserialize;
use zaun_community_engine::CreationPolicy;
use zaun_community_protocol::ids::CommunityId;

use super::ConfigError;

/// Who may create communities, as the file spells it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum CreationMode {
    #[default]
    Closed,
    AllowList,
    Open,
}

/// The engine policy for `mode`; ids are listed only with `allow_list`, and must parse.
pub(super) fn policy(mode: CreationMode, list: &[String]) -> Result<CreationPolicy, ConfigError> {
    if mode != CreationMode::AllowList {
        if !list.is_empty() {
            return Err(ConfigError::AllowListUnused);
        }
        return Ok(match mode {
            CreationMode::Open => CreationPolicy::Open,
            CreationMode::Closed | CreationMode::AllowList => CreationPolicy::Closed,
        });
    }
    if list.is_empty() {
        return Err(ConfigError::AllowListEmpty);
    }
    let ids = list.iter().enumerate().map(|(i, id)| {
        CommunityId::from_b64(id.trim()).map_err(|_| ConfigError::BadCommunityId(i))
    });
    Ok(CreationPolicy::AllowList(ids.collect::<Result<_, _>>()?))
}
