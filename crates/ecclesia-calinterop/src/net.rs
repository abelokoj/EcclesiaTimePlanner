//! SSRF-safe outbound URL validation and bounded HTTP client helpers.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, ToSocketAddrs};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use ureq::Agent;
use url::{Host, Url};

/// Maximum response payload size accepted for ICS feeds and CalDAV responses (10 MiB).
pub const MAX_RESPONSE_BYTES: u64 = 10 * 1024 * 1024;

/// Default total timeout applied to outbound calendar HTTP requests.
pub(crate) const DEFAULT_HTTP_TIMEOUT: Duration = Duration::from_secs(30);

/// Security policy governing which remote hosts and schemes outbound requests may contact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[non_exhaustive]
pub enum NetworkPolicy {
    /// Allow only public `https://` endpoints; reject plaintext HTTP, non-HTTP schemes,
    /// loopback, link-local, RFC 1918 private networks, and local DNS suffixes.
    #[default]
    PublicHttpsOnly,
    /// Allow `https://` and `http://` including loopback and private LAN hosts for
    /// self-hosted Radicale, Baikal, Nextcloud, or local test fixtures.
    AllowLocal,
}

/// Errors produced during outbound URL validation or SSRF enforcement.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NetError {
    /// The supplied string is not a valid URL.
    #[error("invalid url: {0}")]
    InvalidUrl(String),
    /// The URL scheme is disallowed by the active [`NetworkPolicy`].
    #[error("disallowed url scheme '{scheme}'")]
    DisallowedScheme {
        /// Lowercased scheme encountered in the URL.
        scheme: String,
    },
    /// The URL lacks a host component.
    #[error("url is missing a host")]
    MissingHost,
    /// The URL embeds credentials in the authority section where they are forbidden.
    #[error("embedded url credentials are not permitted")]
    EmbeddedCredentials,
    /// The target host or IP address is blocked by SSRF protections.
    #[error("blocked host '{host}': {reason}")]
    BlockedHost {
        /// Target hostname or IP literal.
        host: String,
        /// Human-readable reason for rejection.
        reason: &'static str,
    },
    /// DNS resolution failed or yielded a disallowed private/loopback IP address.
    #[error("host resolution rejected for '{host}': {reason}")]
    ResolutionRejected {
        /// Target hostname.
        host: String,
        /// Reason the resolved address was rejected.
        reason: String,
    },
}

/// Validates an outbound calendar or CalDAV URL against `policy`.
///
/// Under [`NetworkPolicy::PublicHttpsOnly`], only `https://` URLs targeting public
/// hosts are permitted: `file://`, `http://`, loopback (`127.0.0.0/8`, `::1`),
/// link-local / cloud metadata (`169.254.0.0/16`, `fe80::/10`), RFC 1918 private
/// ranges, CGNAT, multicast, unspecified addresses, and `.localhost`/`.local`/`.internal`
/// hostnames are rejected.
///
/// # Errors
/// Returns [`NetError`] if the URL is malformed, uses a disallowed scheme, embeds
/// credentials, or targets a blocked host.
pub fn validate_outbound_url(raw_url: &str, policy: NetworkPolicy) -> Result<Url, NetError> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return Err(NetError::InvalidUrl("url must not be empty".to_owned()));
    }

    let parsed = Url::parse(trimmed).map_err(|err| NetError::InvalidUrl(err.to_string()))?;
    let scheme = parsed.scheme().to_ascii_lowercase();

    match policy {
        NetworkPolicy::PublicHttpsOnly => {
            if scheme != "https" {
                return Err(NetError::DisallowedScheme { scheme });
            }
        }
        NetworkPolicy::AllowLocal => {
            if scheme != "https" && scheme != "http" {
                return Err(NetError::DisallowedScheme { scheme });
            }
        }
    }

    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(NetError::EmbeddedCredentials);
    }

    let Some(host) = parsed.host() else {
        return Err(NetError::MissingHost);
    };

    if matches!(policy, NetworkPolicy::PublicHttpsOnly) {
        validate_public_host(&host)?;
    }

    Ok(parsed)
}

/// Verifies that DNS-resolved IP addresses for `url` are permitted under `policy`.
///
/// Called immediately before issuing a live network request to guard against
/// DNS rebinding or hostnames resolving to private/loopback addresses.
pub(crate) fn verify_resolved_ips(url: &Url, policy: NetworkPolicy) -> Result<(), NetError> {
    if matches!(policy, NetworkPolicy::AllowLocal) {
        return Ok(());
    }
    let Some(host_str) = url.host_str() else {
        return Err(NetError::MissingHost);
    };
    let port = url.port_or_known_default().unwrap_or(443);
    let addrs = (host_str, port)
        .to_socket_addrs()
        .map_err(|err| NetError::ResolutionRejected {
            host: host_str.to_owned(),
            reason: err.to_string(),
        })?;
    for addr in addrs {
        if let Some(reason) = blocked_ip_reason(addr.ip()) {
            return Err(NetError::BlockedHost {
                host: host_str.to_owned(),
                reason,
            });
        }
    }
    Ok(())
}

/// Constructs a hardened [`ureq::Agent`] enforcing `policy`, no automatic redirects,
/// and global timeouts.
pub(crate) fn build_http_agent(policy: NetworkPolicy) -> Agent {
    Agent::config_builder()
        .https_only(matches!(policy, NetworkPolicy::PublicHttpsOnly))
        .http_status_as_error(false)
        .max_redirects(0)
        .allow_non_standard_methods(true)
        .timeout_global(Some(DEFAULT_HTTP_TIMEOUT))
        .user_agent("EcclesiaTimePlanner/0.1")
        .build()
        .new_agent()
}

fn validate_public_host(host: &Host<&str>) -> Result<(), NetError> {
    match host {
        Host::Ipv4(ip) => {
            if let Some(reason) = blocked_ipv4_reason(*ip) {
                return Err(NetError::BlockedHost {
                    host: ip.to_string(),
                    reason,
                });
            }
            Ok(())
        }
        Host::Ipv6(ip) => {
            if let Some(reason) = blocked_ipv6_reason(*ip) {
                return Err(NetError::BlockedHost {
                    host: ip.to_string(),
                    reason,
                });
            }
            Ok(())
        }
        Host::Domain(domain) => {
            let domain = *domain;
            let lower = domain.trim_end_matches('.').to_ascii_lowercase();
            if lower.is_empty() {
                return Err(NetError::MissingHost);
            }
            if lower == "localhost"
                || lower.ends_with(".localhost")
                || lower.ends_with(".local")
                || lower.ends_with(".internal")
                || lower.ends_with(".home.arpa")
                || lower.ends_with(".localdomain")
            {
                return Err(NetError::BlockedHost {
                    host: domain.to_owned(),
                    reason: "local or internal hostname is not allowed",
                });
            }
            // Reject bracketed or bare IP literals that somehow slipped through as a domain.
            if let Ok(ip) = lower.parse::<IpAddr>()
                && let Some(reason) = blocked_ip_reason(ip)
            {
                return Err(NetError::BlockedHost {
                    host: domain.to_owned(),
                    reason,
                });
            }
            Ok(())
        }
    }
}

fn blocked_ip_reason(ip: IpAddr) -> Option<&'static str> {
    match ip {
        IpAddr::V4(v4) => blocked_ipv4_reason(v4),
        IpAddr::V6(v6) => blocked_ipv6_reason(v6),
    }
}

fn blocked_ipv4_reason(ip: Ipv4Addr) -> Option<&'static str> {
    let octets = ip.octets();
    if ip.is_loopback() {
        return Some("loopback address is not allowed");
    }
    if ip.is_private() {
        return Some("RFC 1918 private network address is not allowed");
    }
    if ip.is_link_local() {
        return Some("link-local / metadata address is not allowed");
    }
    if ip.is_unspecified() {
        return Some("unspecified address is not allowed");
    }
    if ip.is_broadcast() {
        return Some("broadcast address is not allowed");
    }
    if ip.is_multicast() {
        return Some("multicast address is not allowed");
    }
    if ip.is_documentation() {
        return Some("documentation range address is not allowed");
    }
    // RFC 6598 Shared Address Space (CGNAT): 100.64.0.0/10.
    if octets[0] == 100 && (octets[1] & 0b1100_0000) == 64 {
        return Some("shared CGNAT address is not allowed");
    }
    // RFC 1122 "This network": 0.0.0.0/8.
    if octets[0] == 0 {
        return Some("zero-network address is not allowed");
    }
    // Benchmarking 198.18.0.0/15 and reserved 240.0.0.0/4.
    if (octets[0] == 198 && (octets[1] == 18 || octets[1] == 19)) || octets[0] >= 240 {
        return Some("reserved IPv4 address is not allowed");
    }
    None
}

fn blocked_ipv6_reason(ip: Ipv6Addr) -> Option<&'static str> {
    if let Some(mapped_v4) = ip.to_ipv4_mapped() {
        return blocked_ipv4_reason(mapped_v4);
    }
    if ip.is_loopback() {
        return Some("IPv6 loopback address is not allowed");
    }
    if ip.is_unspecified() {
        return Some("IPv6 unspecified address is not allowed");
    }
    if ip.is_multicast() {
        return Some("IPv6 multicast address is not allowed");
    }
    let segments = ip.segments();
    // Unique local fc00::/7.
    if (segments[0] & 0xfe00) == 0xfc00 {
        return Some("IPv6 unique-local address is not allowed");
    }
    // Link-local fe80::/10.
    if (segments[0] & 0xffc0) == 0xfe80 {
        return Some("IPv6 link-local address is not allowed");
    }
    // Documentation 2001:db8::/32.
    if segments[0] == 0x2001 && segments[1] == 0x0db8 {
        return Some("IPv6 documentation address is not allowed");
    }
    None
}
