//! OAuth 2.0 helpers for Gmail and Outlook: the consent URL and the SASL XOAUTH2 string.
//!
//! Token exchange and refresh need client ids registered by the project owner and are not
//! part of this package yet; the login wizard offers app passwords until they exist.

use url::Url;

use crate::providers::OAuthKind;

impl OAuthKind {
    /// Consent page of the provider.
    pub fn authorization_endpoint(self) -> &'static str {
        match self {
            OAuthKind::Google => "https://accounts.google.com/o/oauth2/v2/auth",
            OAuthKind::Microsoft => {
                "https://login.microsoftonline.com/common/oauth2/v2.0/authorize"
            }
        }
    }

    /// Scope that gives IMAP and SMTP access.
    pub fn scope(self) -> &'static str {
        match self {
            OAuthKind::Google => "https://mail.google.com/",
            OAuthKind::Microsoft => {
                "https://outlook.office.com/IMAP.AccessAsUser.All \
                 https://outlook.office.com/SMTP.Send offline_access"
            }
        }
    }
}

/// Builds the address the user opens to grant access.
pub fn authorization_url(
    kind: OAuthKind,
    client_id: &str,
    redirect_uri: &str,
    state: &str,
    login_hint: Option<&str>,
) -> String {
    let mut url = Url::parse(kind.authorization_endpoint()).expect("static url");
    {
        let mut q = url.query_pairs_mut();
        q.append_pair("client_id", client_id)
            .append_pair("redirect_uri", redirect_uri)
            .append_pair("response_type", "code")
            .append_pair("scope", kind.scope())
            .append_pair("state", state);
        if kind == OAuthKind::Google {
            q.append_pair("access_type", "offline")
                .append_pair("prompt", "consent");
        }
        if let Some(hint) = login_hint {
            q.append_pair("login_hint", hint);
        }
    }
    url.into()
}

/// Initial client response of the XOAUTH2 SASL mechanism (before base64).
pub fn xoauth2_response(user: &str, access_token: &str) -> String {
    format!("user={user}\u{1}auth=Bearer {access_token}\u{1}\u{1}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn google_url_has_required_parts() {
        let u = authorization_url(
            OAuthKind::Google,
            "id123",
            "http://127.0.0.1:8765/cb",
            "st",
            Some("a@gmail.com"),
        );
        let url = Url::parse(&u).unwrap();
        let q: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(q["client_id"], "id123");
        assert_eq!(q["response_type"], "code");
        assert_eq!(q["scope"], "https://mail.google.com/");
        assert_eq!(q["access_type"], "offline");
        assert_eq!(q["login_hint"], "a@gmail.com");
    }

    #[test]
    fn microsoft_url_asks_for_offline_access() {
        let u = authorization_url(OAuthKind::Microsoft, "x", "http://localhost/cb", "s", None);
        assert!(u.starts_with("https://login.microsoftonline.com/"));
        assert!(u.contains("offline_access"));
    }

    #[test]
    fn xoauth2_format() {
        assert_eq!(
            xoauth2_response("a@b.c", "tok"),
            "user=a@b.c\u{1}auth=Bearer tok\u{1}\u{1}"
        );
    }
}
