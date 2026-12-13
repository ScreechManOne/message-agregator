//! Known mail providers: server settings and hints for the login wizard.

use crate::config::{Security, ServerConfig};

/// How a provider wants the user to authenticate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthHint {
    /// A regular password is accepted.
    Password,
    /// An app password is required (two-factor accounts, Yandex, Mail.ru, Gmail).
    AppPassword,
}

/// Settings for one provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Provider {
    /// Short key, for example `yandex`. Used as a localization key for the hint text.
    pub key: &'static str,
    /// IMAP server.
    pub imap: ServerConfig,
    /// SMTP server.
    pub smtp: ServerConfig,
    /// What the user must enter as the password.
    pub auth: AuthHint,
    /// Where the user creates an app password, shown as a link in the wizard.
    pub app_password_url: Option<&'static str>,
    /// Whether the connector can offer an OAuth flow for this provider.
    pub oauth: Option<OAuthKind>,
}

/// OAuth providers supported by the connector.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OAuthKind {
    /// Google (Gmail).
    Google,
    /// Microsoft (Outlook, Hotmail).
    Microsoft,
}

fn provider(
    key: &'static str,
    imap: &str,
    smtp: &str,
    auth: AuthHint,
    app_password_url: Option<&'static str>,
    oauth: Option<OAuthKind>,
) -> Provider {
    Provider {
        key,
        imap: ServerConfig::new(imap, 993, Security::Tls),
        smtp: ServerConfig::new(smtp, 465, Security::Tls),
        auth,
        app_password_url,
        oauth,
    }
}

/// Looks up a provider by the domain of an address, `None` for unknown domains.
pub fn lookup(domain: &str) -> Option<Provider> {
    let domain = domain.trim().to_ascii_lowercase();
    Some(match domain.as_str() {
        "gmail.com" | "googlemail.com" => provider(
            "gmail",
            "imap.gmail.com",
            "smtp.gmail.com",
            AuthHint::AppPassword,
            Some("https://myaccount.google.com/apppasswords"),
            Some(OAuthKind::Google),
        ),
        "yandex.ru" | "yandex.com" | "yandex.kz" | "yandex.by" | "ya.ru" => provider(
            "yandex",
            "imap.yandex.com",
            "smtp.yandex.com",
            AuthHint::AppPassword,
            Some("https://id.yandex.ru/security/app-passwords"),
            None,
        ),
        "mail.ru" | "inbox.ru" | "list.ru" | "bk.ru" | "internet.ru" => provider(
            "mailru",
            "imap.mail.ru",
            "smtp.mail.ru",
            AuthHint::AppPassword,
            Some("https://account.mail.ru/user/2-step-auth/passwords"),
            None,
        ),
        "outlook.com" | "hotmail.com" | "live.com" | "msn.com" => Provider {
            smtp: ServerConfig::new("smtp-mail.outlook.com", 587, Security::StartTls),
            ..provider(
                "outlook",
                "outlook.office365.com",
                "smtp-mail.outlook.com",
                AuthHint::Password,
                None,
                Some(OAuthKind::Microsoft),
            )
        },
        "icloud.com" | "me.com" | "mac.com" => Provider {
            smtp: ServerConfig::new("smtp.mail.me.com", 587, Security::StartTls),
            ..provider(
                "icloud",
                "imap.mail.me.com",
                "smtp.mail.me.com",
                AuthHint::AppPassword,
                Some("https://account.apple.com/account/manage"),
                None,
            )
        },
        _ => return None,
    })
}

/// Domain part of an address, lower-cased.
pub fn domain_of(address: &str) -> Option<String> {
    let (local, domain) = address.trim().rsplit_once('@')?;
    (!local.is_empty() && domain.contains('.')).then(|| domain.to_ascii_lowercase())
}

/// Best guess for an unknown domain: `imap.<domain>` and `smtp.<domain>` over TLS.
pub fn guess(domain: &str) -> Provider {
    Provider {
        key: "generic",
        imap: ServerConfig::new(format!("imap.{domain}"), 993, Security::Tls),
        smtp: ServerConfig::new(format!("smtp.{domain}"), 465, Security::Tls),
        auth: AuthHint::Password,
        app_password_url: None,
        oauth: None,
    }
}

/// Settings for an address: a known provider or a guess.
pub fn for_address(address: &str) -> Option<Provider> {
    let domain = domain_of(address)?;
    Some(lookup(&domain).unwrap_or_else(|| guess(&domain)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_providers() {
        let p = for_address("Anna@Yandex.ru").unwrap();
        assert_eq!(p.key, "yandex");
        assert_eq!(p.imap.host, "imap.yandex.com");
        assert_eq!(p.auth, AuthHint::AppPassword);
        assert_eq!(for_address("x@mail.ru").unwrap().key, "mailru");
        assert_eq!(
            for_address("x@gmail.com").unwrap().oauth,
            Some(OAuthKind::Google)
        );
        assert_eq!(
            for_address("x@outlook.com").unwrap().smtp.security,
            Security::StartTls
        );
    }

    #[test]
    fn unknown_domain_is_guessed() {
        let p = for_address("me@corp.example").unwrap();
        assert_eq!(p.key, "generic");
        assert_eq!(p.imap.host, "imap.corp.example");
    }

    #[test]
    fn bad_addresses_are_rejected() {
        assert!(for_address("nope").is_none());
        assert!(for_address("@x.y").is_none());
        assert!(for_address("a@localhost").is_none());
    }
}
