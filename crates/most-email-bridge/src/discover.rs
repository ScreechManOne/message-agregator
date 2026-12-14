//! Finding the IMAP and SMTP servers of an address.
//!
//! Order: the built-in list of providers, then the provider's own autoconfig file (the format
//! Thunderbird uses), then the Thunderbird database, then common host names that answer on
//! the standard ports. When nothing works the wizard asks the user for the hosts.

use std::net::SocketAddr;
use std::time::Duration;

use async_trait::async_trait;
use connector_email::config::{Security, ServerConfig};
use connector_email::providers::{self, AuthHint, OAuthKind};
use quick_xml::Reader;
use quick_xml::events::Event;

use crate::netguard::{self, GuardError};

const FETCH_LIMIT: usize = 128 * 1024;
const FETCH_TIMEOUT: Duration = Duration::from_secs(6);
const PROBE_TIMEOUT: Duration = Duration::from_secs(4);

/// Servers found for an address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Discovered {
    /// IMAP server (TLS).
    pub imap: ServerConfig,
    /// SMTP server (TLS or STARTTLS).
    pub smtp: ServerConfig,
    /// Key of a known provider, `generic` for found or guessed servers.
    pub provider: String,
    /// Whether the provider wants an app password.
    pub needs_app_password: bool,
    /// Where the user creates an app password.
    pub app_password_url: Option<String>,
    /// OAuth flavour of the provider, if any.
    pub oauth: Option<OAuthKind>,
}

/// Why no servers were found.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DiscoverError {
    /// The address is malformed.
    #[error("the address looks wrong")]
    BadAddress,
    /// The user has to enter the servers.
    #[error("the servers could not be detected")]
    NotFound,
    /// A server name points into a private network.
    #[error("the server address is not a public internet address")]
    Private,
}

impl From<GuardError> for DiscoverError {
    fn from(e: GuardError) -> Self {
        match e {
            GuardError::Private => DiscoverError::Private,
            GuardError::Unresolved => DiscoverError::NotFound,
        }
    }
}

/// Finds servers. A trait so tests can supply fixed servers.
#[async_trait]
pub trait Resolver: Send + Sync {
    /// Servers for an address.
    async fn discover(&self, address: &str) -> Result<Discovered, DiscoverError>;
    /// Checks servers entered by hand (public address, supported security).
    async fn check_manual(
        &self,
        imap: &ServerConfig,
        smtp: &ServerConfig,
    ) -> Result<(), DiscoverError>;
}

/// The resolver used in production.
#[derive(Debug, Clone, Default)]
pub struct NetResolver {
    /// Skip the private-address check. Never set in production.
    pub allow_private: bool,
}

fn from_provider(p: providers::Provider) -> Discovered {
    Discovered {
        imap: p.imap,
        smtp: p.smtp,
        provider: p.key.to_owned(),
        needs_app_password: p.auth == AuthHint::AppPassword,
        app_password_url: p.app_password_url.map(str::to_owned),
        oauth: p.oauth,
    }
}

fn found(imap: ServerConfig, smtp: ServerConfig) -> Discovered {
    Discovered {
        imap,
        smtp,
        provider: "generic".into(),
        needs_app_password: false,
        app_password_url: None,
        oauth: None,
    }
}

#[async_trait]
impl Resolver for NetResolver {
    async fn discover(&self, address: &str) -> Result<Discovered, DiscoverError> {
        let domain = providers::domain_of(address).ok_or(DiscoverError::BadAddress)?;
        if let Some(p) = providers::lookup(&domain) {
            return Ok(from_provider(p));
        }
        for url in autoconfig_urls(&domain, address) {
            if let Some(xml) = self.fetch(&url).await
                && let Some((imap, smtp)) = parse_autoconfig(&xml)
                && self.check_manual(&imap, &smtp).await.is_ok()
            {
                return Ok(found(imap, smtp));
            }
        }
        self.probe(&domain).await
    }

    async fn check_manual(
        &self,
        imap: &ServerConfig,
        smtp: &ServerConfig,
    ) -> Result<(), DiscoverError> {
        if imap.security != Security::Tls {
            return Err(DiscoverError::NotFound);
        }
        if smtp.security == Security::Plain {
            return Err(DiscoverError::NotFound);
        }
        netguard::resolve_public(&imap.host, imap.port, self.allow_private).await?;
        netguard::resolve_public(&smtp.host, smtp.port, self.allow_private).await?;
        Ok(())
    }
}

impl NetResolver {
    /// Downloads a small text file over HTTPS from a checked public address.
    async fn fetch(&self, url: &str) -> Option<String> {
        let parsed = url::Url::parse(url).ok()?;
        let host = parsed.host_str()?.to_owned();
        let addrs = netguard::resolve_public(&host, 443, self.allow_private)
            .await
            .ok()?;
        let client = reqwest::Client::builder()
            .timeout(FETCH_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            // Pin the checked addresses so the name cannot resolve elsewhere a second time.
            .resolve_to_addrs(&host, &addrs)
            .build()
            .ok()?;
        let resp = client.get(url).send().await.ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let bytes = resp.bytes().await.ok()?;
        (bytes.len() <= FETCH_LIMIT).then(|| String::from_utf8_lossy(&bytes).into_owned())
    }

    /// Tries common host names on the standard ports.
    async fn probe(&self, domain: &str) -> Result<Discovered, DiscoverError> {
        let mut private = false;
        let mut imap = None;
        for host in [
            format!("imap.{domain}"),
            format!("mail.{domain}"),
            domain.to_owned(),
        ] {
            match self.reachable(&host, 993).await {
                Ok(true) => {
                    imap = Some(ServerConfig::new(host, 993, Security::Tls));
                    break;
                }
                Ok(false) => {}
                Err(GuardError::Private) => private = true,
                Err(GuardError::Unresolved) => {}
            }
        }
        let mut smtp = None;
        for (host, port, sec) in [
            (format!("smtp.{domain}"), 465, Security::Tls),
            (format!("mail.{domain}"), 465, Security::Tls),
            (format!("smtp.{domain}"), 587, Security::StartTls),
            (format!("mail.{domain}"), 587, Security::StartTls),
        ] {
            match self.reachable(&host, port).await {
                Ok(true) => {
                    smtp = Some(ServerConfig::new(host, port, sec));
                    break;
                }
                Ok(false) => {}
                Err(GuardError::Private) => private = true,
                Err(GuardError::Unresolved) => {}
            }
        }
        match (imap, smtp) {
            (Some(i), Some(s)) => Ok(found(i, s)),
            _ if private => Err(DiscoverError::Private),
            _ => Err(DiscoverError::NotFound),
        }
    }

    async fn reachable(&self, host: &str, port: u16) -> Result<bool, GuardError> {
        let addrs: Vec<SocketAddr> =
            netguard::resolve_public(host, port, self.allow_private).await?;
        for addr in addrs {
            if let Ok(Ok(_)) =
                tokio::time::timeout(PROBE_TIMEOUT, tokio::net::TcpStream::connect(addr)).await
            {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// Places where a provider may publish its settings, best first.
pub fn autoconfig_urls(domain: &str, address: &str) -> Vec<String> {
    let email: String = url::form_urlencoded::byte_serialize(address.as_bytes()).collect();
    vec![
        format!("https://autoconfig.{domain}/mail/config-v1.1.xml?emailaddress={email}"),
        format!(
            "https://{domain}/.well-known/autoconfig/mail/config-v1.1.xml?emailaddress={email}"
        ),
        format!("https://autoconfig.thunderbird.net/v1.1/{domain}"),
    ]
}

#[derive(Default)]
struct Draft {
    kind: String,
    host: String,
    port: u16,
    socket: String,
}

/// Reads the servers out of an autoconfig file: the first IMAP server over TLS and the first
/// SMTP server over TLS or STARTTLS.
pub fn parse_autoconfig(xml: &str) -> Option<(ServerConfig, ServerConfig)> {
    let mut reader = Reader::from_str(xml);
    let mut stack: Vec<String> = Vec::new();
    let mut current: Option<Draft> = None;
    let mut imap = None;
    let mut smtp = None;
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                if name == "incomingServer" || name == "outgoingServer" {
                    let kind = e
                        .attributes()
                        .flatten()
                        .find(|a| a.key.as_ref() == b"type")
                        .map(|a| String::from_utf8_lossy(&a.value).into_owned())
                        .unwrap_or_default();
                    current = Some(Draft {
                        kind,
                        ..Draft::default()
                    });
                }
                stack.push(name);
            }
            Ok(Event::Text(t)) => {
                if let (Some(d), Some(field)) = (current.as_mut(), stack.last()) {
                    let text = t.decode().ok()?.trim().to_owned();
                    match field.as_str() {
                        "hostname" => d.host = text,
                        "port" => d.port = text.parse().unwrap_or(0),
                        "socketType" => d.socket = text.to_ascii_uppercase(),
                        _ => {}
                    }
                }
            }
            Ok(Event::End(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                stack.pop();
                if (name == "incomingServer" || name == "outgoingServer")
                    && let Some(d) = current.take()
                    && !d.host.is_empty()
                    && d.port != 0
                    && !d.host.contains('%')
                {
                    match (name.as_str(), d.kind.as_str(), d.socket.as_str()) {
                        ("incomingServer", "imap", "SSL") if imap.is_none() => {
                            imap = Some(ServerConfig::new(d.host, d.port, Security::Tls));
                        }
                        ("outgoingServer", "smtp", "SSL") if smtp.is_none() => {
                            smtp = Some(ServerConfig::new(d.host, d.port, Security::Tls));
                        }
                        ("outgoingServer", "smtp", "STARTTLS") if smtp.is_none() => {
                            smtp = Some(ServerConfig::new(d.host, d.port, Security::StartTls));
                        }
                        _ => {}
                    }
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    Some((imap?, smtp?))
}

/// Reads `host` or `host:port` typed by the user. The default port is the one for `default`.
pub fn parse_host(text: &str, default_port: u16) -> Option<(String, u16)> {
    let text = text.trim();
    if text.is_empty() || text.contains(char::is_whitespace) || text.contains('/') {
        return None;
    }
    match text.rsplit_once(':') {
        Some((host, port)) if !host.is_empty() => Some((host.to_owned(), port.parse().ok()?)),
        Some(_) => None,
        None => Some((text.to_owned(), default_port)),
    }
}

/// The SMTP security for a port typed by the user: 587 is STARTTLS, anything else TLS.
pub fn smtp_security(port: u16) -> Security {
    if port == 587 {
        Security::StartTls
    } else {
        Security::Tls
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const THUNDERBIRD: &str = r#"<?xml version="1.0"?>
<clientConfig version="1.1">
  <emailProvider id="example.org">
    <incomingServer type="imap">
      <hostname>imap.example.org</hostname><port>143</port><socketType>STARTTLS</socketType>
      <username>%EMAILADDRESS%</username>
    </incomingServer>
    <incomingServer type="imap">
      <hostname>imap.example.org</hostname><port>993</port><socketType>SSL</socketType>
    </incomingServer>
    <outgoingServer type="smtp">
      <hostname>smtp.example.org</hostname><port>587</port><socketType>STARTTLS</socketType>
    </outgoingServer>
  </emailProvider>
</clientConfig>"#;

    #[test]
    fn reads_autoconfig() {
        let (imap, smtp) = parse_autoconfig(THUNDERBIRD).unwrap();
        assert_eq!(
            imap,
            ServerConfig::new("imap.example.org", 993, Security::Tls)
        );
        assert_eq!(
            smtp,
            ServerConfig::new("smtp.example.org", 587, Security::StartTls)
        );
    }

    #[test]
    fn plain_text_servers_are_never_taken() {
        let xml = r#"<clientConfig><emailProvider>
            <incomingServer type="imap"><hostname>h</hostname><port>143</port><socketType>plain</socketType></incomingServer>
            <outgoingServer type="smtp"><hostname>h</hostname><port>25</port><socketType>plain</socketType></outgoingServer>
            </emailProvider></clientConfig>"#;
        assert!(parse_autoconfig(xml).is_none());
        assert!(parse_autoconfig("not xml").is_none());
    }

    #[test]
    fn placeholders_in_hosts_are_skipped() {
        let xml = r#"<clientConfig><emailProvider>
            <incomingServer type="imap"><hostname>imap.%EMAILDOMAIN%</hostname><port>993</port><socketType>SSL</socketType></incomingServer>
            <outgoingServer type="smtp"><hostname>smtp.x.org</hostname><port>465</port><socketType>SSL</socketType></outgoingServer>
            </emailProvider></clientConfig>"#;
        assert!(parse_autoconfig(xml).is_none());
    }

    #[test]
    fn host_input() {
        assert_eq!(
            parse_host("imap.x.org", 993),
            Some(("imap.x.org".into(), 993))
        );
        assert_eq!(
            parse_host(" smtp.x.org:587 ", 465),
            Some(("smtp.x.org".into(), 587))
        );
        assert_eq!(parse_host("a b", 1), None);
        assert_eq!(parse_host("x/y", 1), None);
        assert_eq!(parse_host("x:abc", 1), None);
        assert_eq!(smtp_security(587), Security::StartTls);
        assert_eq!(smtp_security(465), Security::Tls);
    }

    #[tokio::test]
    async fn known_provider_needs_no_network() {
        let d = NetResolver::default()
            .discover("ann@yandex.ru")
            .await
            .unwrap();
        assert_eq!(d.provider, "yandex");
        assert!(d.needs_app_password);
        assert_eq!(
            NetResolver::default().discover("nonsense").await,
            Err(DiscoverError::BadAddress)
        );
    }

    #[tokio::test]
    async fn manual_servers_in_private_networks_are_refused() {
        let r = NetResolver::default();
        let imap = ServerConfig::new("localhost", 993, Security::Tls);
        let smtp = ServerConfig::new("localhost", 465, Security::Tls);
        assert_eq!(
            r.check_manual(&imap, &smtp).await,
            Err(DiscoverError::Private)
        );
        let plain = ServerConfig::new("x.org", 143, Security::Plain);
        assert_eq!(
            r.check_manual(&plain, &smtp).await,
            Err(DiscoverError::NotFound)
        );
    }
}
