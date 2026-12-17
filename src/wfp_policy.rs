//! Wire contract and strict policy for the Windows exact-app backend.
//! The desktop controller must not turn an unavailable backend into a successful no-op.

use std::collections::BTreeSet;
use std::net::{IpAddr, SocketAddr};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Capability {
    Unavailable,
    /// A signed and compatible driver, a registered IPv4 callout, and a ready TCP broker.
    WfpTcpV4,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Transport {
    Tcp,
    Udp,
    Other,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Route {
    Direct,
    RedirectToOwnedBroker,
}

/// Identifier returned by FwpmGetAppIdFromFileName0, not a filename or glob.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct AppId(Vec<u8>);

impl AppId {
    pub fn from_wfp_bytes(bytes: Vec<u8>) -> Result<Self, &'static str> {
        if !(2..=65_534).contains(&bytes.len()) || bytes.len() % 2 != 0 {
            return Err("invalid WFP app ID byte length");
        }
        Ok(Self(bytes))
    }
}

/// A candidate only becomes active after the service reports this exact revision
/// committed by the same still-healthy backend session. A local JSON write is not an ack.
#[derive(Debug, Default)]
pub struct Snapshot {
    session: Option<u128>,
    confirmed: Option<u64>,
}

impl Snapshot {
    pub fn backend_changed(&mut self, session: Option<u128>) {
        if self.session != session {
            self.session = session;
            self.confirmed = None;
        }
    }

    pub fn acknowledge(&mut self, session: u128, expected: u64, committed: u64) -> bool {
        if self.session == Some(session)
            && expected == committed
            && self.confirmed.is_none_or(|old| committed >= old)
        {
            self.confirmed = Some(committed);
            true
        } else {
            false
        }
    }

    pub fn is_live(&self, desired: u64) -> bool {
        self.session.is_some() && self.confirmed == Some(desired)
    }
}

#[derive(Debug, Default)]
pub struct Policy {
    selected: BTreeSet<AppId>,
    excluded: BTreeSet<AppId>,
}

impl Policy {
    pub fn compile(
        selected: impl IntoIterator<Item = AppId>,
        excluded: impl IntoIterator<Item = AppId>,
    ) -> Self {
        Self {
            selected: selected.into_iter().collect(),
            excluded: excluded.into_iter().collect(),
        }
    }

    /// Driver-level intention only; this function never creates a WFP filter.
    /// No process launch, DNS hijack, TUN, or Windows proxy setting is implied.
    pub fn classify(
        &self,
        cap: Capability,
        transport: Transport,
        owner: Option<&AppId>,
        destination: SocketAddr,
    ) -> Route {
        if cap != Capability::WfpTcpV4
            || transport != Transport::Tcp
            || destination.port() == 53
        {
            return Route::Direct;
        }
        let IpAddr::V4(ip) = destination.ip() else {
            return Route::Direct;
        };
        let [first, _, _, _] = ip.octets();
        if first == 0
            || ip.is_loopback()
            || ip.is_private()
            || ip.is_link_local()
            || ip.is_multicast()
            || ip.is_broadcast()
            || first >= 240
        {
            return Route::Direct;
        }
        match owner {
            Some(owner) if self.selected.contains(owner) && !self.excluded.contains(owner) => {
                Route::RedirectToOwnedBroker
            }
            _ => Route::Direct,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(n: u8) -> AppId {
        AppId::from_wfp_bytes(vec![n, 0]).unwrap()
    }

    #[test]
    fn exact_identity_and_exclusion_precede_redirect() {
        let (selected, other, game) = (app(1), app(2), app(3));
        let policy = Policy::compile([selected.clone(), game.clone()], [game.clone()]);
        let dest = "192.0.2.80:443".parse().unwrap();
        use {Capability::WfpTcpV4, Transport::Tcp};
        assert_eq!(policy.classify(WfpTcpV4, Tcp, Some(&selected), dest), Route::RedirectToOwnedBroker);
        for owner in [None, Some(&other), Some(&game)] {
            assert_eq!(policy.classify(WfpTcpV4, Tcp, owner, dest), Route::Direct);
        }
        assert_eq!(policy.classify(Capability::Unavailable, Tcp, Some(&selected), dest), Route::Direct);
    }

    #[test]
    fn no_tcp_promise_for_lan_dns_udp_or_ipv6() {
        let selected = app(2);
        let policy = Policy::compile([selected.clone()], []);
        for (protocol, address) in [
            (Transport::Tcp, "127.0.0.1:443"),
            (Transport::Tcp, "10.0.0.1:443"),
            (Transport::Tcp, "169.254.5.1:443"),
            (Transport::Tcp, "192.0.2.53:53"),
            (Transport::Tcp, "[2001:db8::1]:443"),
            (Transport::Udp, "192.0.2.80:443"),
        ] {
            assert_eq!(policy.classify(Capability::WfpTcpV4, protocol, Some(&selected), address.parse().unwrap()), Route::Direct);
        }
    }

    #[test]
    fn visible_live_state_needs_current_ack() {
        let mut snapshot = Snapshot::default();
        snapshot.backend_changed(Some(1));
        assert!(!snapshot.acknowledge(9, 4, 4));
        assert!(!snapshot.acknowledge(1, 4, 3));
        assert!(!snapshot.is_live(4));
        assert!(snapshot.acknowledge(1, 4, 4));
        assert!(snapshot.is_live(4));
        assert!(!snapshot.is_live(5));
        assert!(!snapshot.acknowledge(1, 3, 3));
        snapshot.backend_changed(Some(2));
        assert!(!snapshot.is_live(4));
    }
}
