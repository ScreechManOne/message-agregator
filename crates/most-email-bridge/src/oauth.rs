//! OAuth 2.0 (Gmail and Outlook). Switched off until the owner of the server registers client
//! ids with Google and Microsoft: without them the flows are not even listed.
//!
//! Settings (all optional): `EMAIL_PUBLIC_URL` (the public address of the server, for the
//! redirect), `OAUTH_GOOGLE_CLIENT_ID`, `OAUTH_GOOGLE_CLIENT_SECRET`,
//! `OAUTH_MICROSOFT_CLIENT_ID`, `OAUTH_MICROSOFT_CLIENT_SECRET`.

use std::time::Duration;

use connector_email::providers::OAuthKind;
use serde::Deserialize;

use crate::store::AuthKind;

/// Path of the redirect target on the public address of the server.
pub const CALLBACK_PATH: &str = "/_most/email/oauth/callback";

/// Client id and secret of one provider.
#[derive(Clone, PartialEq, Eq)]
pub struct OAuthClient {
    /// Public client id.
    pub client_id: String,
    /// Client secret.
    pub client_secret: String,
}

impl std::fmt::Debug for OAuthClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OAuthClient")
            .field("client_id", &self.client_id)
            .finish_non_exhaustive()
    }
}

/// OAuth configuration of the whole service.
#[derive(Debug, Clone, Default)]
pub struct OAuthSettings {
    /// Public address of the server, for example `https://chat.example.org`.
    pub public_url: Option<String>,
    /// Google client.
    pub google: Option<OAuthClient>,
    /// Microsoft client.
    pub microsoft: Option<OAuthClient>,
    /// Replaces both token endpoints. For tests.
    pub token_url_override: Option<String>,
}

impl OAuthSettings {
    /// Reads the settings with `var` (environment lookup).
    pub fn from_env(var: &dyn Fn(&str) -> Option<String>) -> Self {
        Self {
            public_url: var("EMAIL_PUBLIC_URL").map(|u| u.trim_end_matches('/').to_owned()),
            google: OAuthClient::from_vars(
                var("OAUTH_GOOGLE_CLIENT_ID"),
                var("OAUTH_GOOGLE_CLIENT_SECRET"),
            ),
            microsoft: OAuthClient::from_vars(
                var("OAUTH_MICROSOFT_CLIENT_ID"),
                var("OAUTH_MICROSOFT_CLIENT_SECRET"),
            ),
            token_url_override: None,
        }
    }

    /// The client of a provider, only when the redirect address is known too.
    pub fn client(&self, kind: OAuthKind) -> Option<&OAuthClient> {
        self.public_url.as_ref()?;
        match kind {
            OAuthKind::Google => self.google.as_ref(),
            OAuthKind::Microsoft => self.microsoft.as_ref(),
        }
    }

    /// Where the provider sends the user back.
    pub fn redirect_uri(&self) -> Option<String> {
        self.public_url
            .as_ref()
            .map(|u| format!("{u}{CALLBACK_PATH}"))
    }

    fn token_url(&self, kind: OAuthKind) -> String {
        self.token_url_override
            .clone()
            .unwrap_or_else(|| match kind {
                OAuthKind::Google => "https://oauth2.googleapis.com/token".into(),
                OAuthKind::Microsoft => {
                    "https://login.microsoftonline.com/common/oauth2/v2.0/token".into()
                }
            })
    }
}

/// Maps OAuth providers to the stored kind and back.
pub fn auth_kind(kind: OAuthKind) -> AuthKind {
    match kind {
        OAuthKind::Google => AuthKind::OauthGoogle,
        OAuthKind::Microsoft => AuthKind::OauthMicrosoft,
    }
}

/// The provider of an OAuth login, `None` for password logins.
pub fn oauth_kind(auth: AuthKind) -> Option<OAuthKind> {
    match auth {
        AuthKind::Password => None,
        AuthKind::OauthGoogle => Some(OAuthKind::Google),
        AuthKind::OauthMicrosoft => Some(OAuthKind::Microsoft),
    }
}

/// Tokens from the token endpoint.
#[derive(Clone)]
pub struct Tokens {
    /// Short-lived access token.
    pub access_token: String,
    /// Refresh token. Providers omit it on refresh, then the old one stays valid.
    pub refresh_token: Option<String>,
    /// Lifetime of the access token.
    pub expires_in: Duration,
}

impl std::fmt::Debug for Tokens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Tokens(***)")
    }
}

/// Why a token request failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OAuthError {
    /// The provider refused the grant: the user must log in again.
    #[error("the provider rejected the authorization")]
    Rejected,
    /// The provider could not be reached or answered nonsense.
    #[error("token endpoint failed: {0}")]
    Failed(String),
}

#[derive(Deserialize)]
struct TokenAnswer {
    access_token: Option<String>,
    refresh_token: Option<String>,
    expires_in: Option<u64>,
    error: Option<String>,
}

async fn token_request(
    http: &reqwest::Client,
    settings: &OAuthSettings,
    kind: OAuthKind,
    form: &[(&str, &str)],
) -> Result<Tokens, OAuthError> {
    let resp = http
        .post(settings.token_url(kind))
        .timeout(Duration::from_secs(20))
        .form(form)
        .send()
        .await
        .map_err(|e| OAuthError::Failed(e.without_url().to_string()))?;
    let status = resp.status();
    let answer: TokenAnswer = resp
        .json()
        .await
        .map_err(|_| OAuthError::Failed(format!("bad answer ({status})")))?;
    if let Some(err) = answer.error {
        return Err(if err == "invalid_grant" || err == "invalid_client" {
            OAuthError::Rejected
        } else {
            OAuthError::Failed(err)
        });
    }
    match answer.access_token {
        Some(access_token) if status.is_success() => Ok(Tokens {
            access_token,
            refresh_token: answer.refresh_token,
            expires_in: Duration::from_secs(answer.expires_in.unwrap_or(3600)),
        }),
        _ => Err(OAuthError::Failed(format!("unexpected answer ({status})"))),
    }
}

/// Trades the code from the redirect for tokens.
pub async fn exchange_code(
    http: &reqwest::Client,
    settings: &OAuthSettings,
    kind: OAuthKind,
    code: &str,
) -> Result<Tokens, OAuthError> {
    let (Some(client), Some(redirect)) = (settings.client(kind), settings.redirect_uri()) else {
        return Err(OAuthError::Failed("OAuth is not configured".into()));
    };
    token_request(
        http,
        settings,
        kind,
        &[
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", &redirect),
            ("client_id", &client.client_id),
            ("client_secret", &client.client_secret),
        ],
    )
    .await
}

/// Gets a new access token.
pub async fn refresh(
    http: &reqwest::Client,
    settings: &OAuthSettings,
    kind: OAuthKind,
    refresh_token: &str,
) -> Result<Tokens, OAuthError> {
    let Some(client) = settings.client(kind) else {
        return Err(OAuthError::Failed("OAuth is not configured".into()));
    };
    token_request(
        http,
        settings,
        kind,
        &[
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token),
            ("client_id", &client.client_id),
            ("client_secret", &client.client_secret),
        ],
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_without_client_or_public_url() {
        let none = OAuthSettings::from_env(&|_| None);
        assert!(none.client(OAuthKind::Google).is_none());
        let only_client = OAuthSettings::from_env(&|k| {
            matches!(k, "OAUTH_GOOGLE_CLIENT_ID" | "OAUTH_GOOGLE_CLIENT_SECRET")
                .then(|| "x".to_owned())
        });
        assert!(
            only_client.client(OAuthKind::Google).is_none(),
            "needs EMAIL_PUBLIC_URL too"
        );
        let all = OAuthSettings::from_env(&|k| {
            matches!(
                k,
                "OAUTH_GOOGLE_CLIENT_ID" | "OAUTH_GOOGLE_CLIENT_SECRET" | "EMAIL_PUBLIC_URL"
            )
            .then(|| "https://chat.example.org/".to_owned())
        });
        assert!(all.client(OAuthKind::Google).is_some());
        assert!(all.client(OAuthKind::Microsoft).is_none());
        assert_eq!(
            all.redirect_uri().unwrap(),
            "https://chat.example.org/_most/email/oauth/callback"
        );
    }

    #[test]
    fn kinds_roundtrip() {
        for k in [OAuthKind::Google, OAuthKind::Microsoft] {
            assert_eq!(oauth_kind(auth_kind(k)), Some(k));
        }
        assert_eq!(oauth_kind(AuthKind::Password), None);
    }
}
