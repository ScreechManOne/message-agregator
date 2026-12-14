//! Protection against server-side request forgery.
//!
//! The user chooses the mail servers, so without a check a user could point the bridge at
//! `postgres:5432` or `169.254.169.254`. Every host is resolved first and refused when any
//! address is not a public one.

use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use tokio::net::lookup_host;

/// Whether an address is a public internet address.
pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            !(v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_multicast()
                || v4.is_documentation()
                // Carrier-grade NAT, 100.64.0.0/10.
                || (o[0] == 100 && (o[1] & 0xC0) == 64)
                // Benchmarking, 198.18.0.0/15, and reserved, 240.0.0.0/4.
                || (o[0] == 198 && (o[1] & 0xFE) == 18)
                || o[0] >= 240
                || o[0] == 0)
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_public(IpAddr::V4(v4));
            }
            let seg = v6.segments();
            !(v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                // Unique local fc00::/7 and link-local fe80::/10.
                || (seg[0] & 0xFE00) == 0xFC00
                || (seg[0] & 0xFFC0) == 0xFE80
                // Documentation 2001:db8::/32.
                || (seg[0] == 0x2001 && seg[1] == 0x0DB8))
        }
    }
}

/// Why a host was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum GuardError {
    /// The name does not resolve.
    #[error("the server name does not resolve")]
    Unresolved,
    /// The name points into a private network.
    #[error("the server address is not a public internet address")]
    Private,
}

/// Resolves `host:port` and returns the addresses when all of them are public.
/// With `allow_private` the check is skipped (tests and local test servers only).
pub async fn resolve_public(
    host: &str,
    port: u16,
    allow_private: bool,
) -> Result<Vec<SocketAddr>, GuardError> {
    let addrs: Vec<SocketAddr> =
        tokio::time::timeout(Duration::from_secs(5), lookup_host((host, port)))
            .await
            .map_err(|_| GuardError::Unresolved)?
            .map_err(|_| GuardError::Unresolved)?
            .collect();
    if addrs.is_empty() {
        return Err(GuardError::Unresolved);
    }
    if !allow_private && addrs.iter().any(|a| !is_public(a.ip())) {
        return Err(GuardError::Private);
    }
    Ok(addrs)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn private_ranges_are_refused() {
        for a in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "224.0.0.1",
            "::1",
            "fe80::1",
            "fd00::1",
            "::ffff:10.0.0.1",
        ] {
            assert!(!is_public(ip(a)), "{a} must be refused");
        }
    }

    #[test]
    fn public_addresses_pass() {
        for a in ["8.8.8.8", "93.184.216.34", "172.32.0.1", "2606:4700::1111"] {
            assert!(is_public(ip(a)), "{a} must pass");
        }
    }

    #[tokio::test]
    async fn localhost_is_refused_unless_allowed() {
        assert_eq!(
            resolve_public("localhost", 25, false).await,
            Err(GuardError::Private)
        );
        assert!(resolve_public("localhost", 25, true).await.is_ok());
    }
}
