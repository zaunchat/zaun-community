//! Which address the session reached the host at (§4.2 field 5, §8.6).

/// How the client reached the host. A welcome that proves a community is accepted only when
/// the dialled address is one of its delegation's `host_addresses`, byte for byte: otherwise
/// whoever answered may be relaying the real host (an invitation link pointing elsewhere),
/// and an invitation secret, a registration or a reauth would go to it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Dialled {
    /// Not said: every welcome that proves a community is refused
    /// ([`crate::client::WelcomeError::HostAddressNotDelegated`]).
    #[default]
    Unknown,
    /// The SimpleX contact address the connection was made to (an invitation link's
    /// `host_address`, or one of a verified delegation's `host_addresses`).
    Address(String),
    /// An in-process link to the host itself (a host-run bot): no address was dialled, so
    /// none is checked.
    Local,
}

impl Dialled {
    /// Whether this is one of `addresses`, or a local link.
    #[must_use]
    pub fn delegated(&self, addresses: &[String]) -> bool {
        match self {
            Self::Unknown => false,
            Self::Address(a) => addresses.iter().any(|d| d.as_bytes() == a.as_bytes()),
            Self::Local => true,
        }
    }
}
