//! Grants by name, as `zaun-host bot install --grant` and `bot grant --capabilities` write
//! them: permission names (`SEND_MESSAGES`), `message_content`, `members`, `presence`,
//! `timers`, `attachments`, `voice`, `dms`, `review`, `storage:<MiB>`, `network:<host>`,
//! `local_network:<host:port>`.

use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::bot::GrantChoice;
use zaun_community_protocol::command::object::Capabilities;

/// Adds one capability name to `caps`; `Ok(false)` when it is not a capability.
fn capability(caps: &mut Capabilities, name: &str) -> Result<bool, String> {
    match name {
        "message_content" => caps.message_content = true,
        "members" => caps.members = true,
        "presence" => caps.presence = true,
        "timers" => caps.timers = true,
        "attachments" => caps.attachments = true,
        "voice" => caps.voice = true,
        "dms" => caps.dms = true,
        "review" => caps.review = true,
        _ => {
            if let Some(mib) = name.strip_prefix("storage:") {
                let mib: u64 = mib
                    .parse()
                    .map_err(|_| format!("{name}: MiB is a number"))?;
                caps.storage_bytes = mib << 20;
            } else if let Some(host) = name.strip_prefix("network:") {
                caps.network.push(host.to_owned());
            } else if let Some(addr) = name.strip_prefix("local_network:") {
                caps.local_network.push(addr.to_owned());
            } else {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

/// Capabilities from names.
pub(super) fn capabilities(names: &[String]) -> Result<Capabilities, String> {
    let mut caps = Capabilities::default();
    for name in names {
        if !capability(&mut caps, name)? {
            return Err(format!("{name}: not a capability"));
        }
    }
    Ok(caps)
}

/// Permission bits and capabilities from one list of names.
pub(super) fn choice(names: &[String]) -> Result<GrantChoice, String> {
    let mut caps = Capabilities::default();
    let mut bits = Permissions::empty();
    for name in names {
        if capability(&mut caps, name)? {
            continue;
        }
        let bit = Permissions::from_name(&name.to_ascii_uppercase())
            .ok_or_else(|| format!("{name}: not a permission or capability"))?;
        bits |= bit;
    }
    Ok(GrantChoice {
        permissions: Some(bits),
        capabilities: Some(caps),
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn review_is_a_capability_by_name() {
        let caps = super::capabilities(&["review".to_owned(), "dms".to_owned()]).unwrap();
        assert!(caps.review && caps.dms);
        let choice = super::choice(&["SEND_MESSAGES".to_owned(), "review".to_owned()]).unwrap();
        assert!(choice.capabilities.is_some_and(|c| c.review));
    }
}
