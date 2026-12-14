//! Login wizard in the shape of the mautrix bridgev2 provisioning API, so that `most-bridges`
//! and the connection wizard of the app drive this bridge like any other.
//!
//! Flows: `app_password` (address and app password, servers found automatically) and, only when
//! configured, `oauth_google` and `oauth_microsoft`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::http::StatusCode;
use connector_email::config::ServerConfig;
use connector_email::providers::{self, OAuthKind};
use serde_json::{Value, json};
use tokio::sync::Notify;

use crate::bridge::Bridge;
use crate::discover::{self, DiscoverError, Discovered};
use crate::error::BridgeError;
use crate::oauth::{self, OAuthError, Tokens};
use crate::secrets::{Credentials, NewLogin};
use crate::store::{AuthKind, ServerSpec};

/// Id of the flow with an app password.
pub const FLOW_APP_PASSWORD: &str = "app_password";
/// Id of the Google OAuth flow.
pub const FLOW_OAUTH_GOOGLE: &str = "oauth_google";
/// Id of the Microsoft OAuth flow.
pub const FLOW_OAUTH_MICROSOFT: &str = "oauth_microsoft";

const STEP_CREDENTIALS: &str = "io.most.email.credentials";
const STEP_SERVERS: &str = "io.most.email.servers";
const STEP_OAUTH_ADDRESS: &str = "io.most.email.oauth_address";
const STEP_OAUTH_WAIT: &str = "io.most.email.oauth";
const STEP_COMPLETE: &str = "io.most.email.complete";
const SESSION_TTL: Duration = Duration::from_secs(20 * 60);
const OAUTH_WAIT: Duration = Duration::from_secs(120);
const MAX_SESSIONS: usize = 500;

/// An error answer of the provisioning API.
#[derive(Debug, Clone)]
pub struct ApiError {
    /// HTTP status.
    pub status: StatusCode,
    /// Matrix style error code.
    pub errcode: &'static str,
    /// Text for the user.
    pub error: String,
}

impl ApiError {
    fn new(status: StatusCode, errcode: &'static str, error: impl Into<String>) -> Self {
        Self {
            status,
            errcode,
            error: error.into(),
        }
    }

    fn invalid(error: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "M_INVALID_PARAM", error)
    }

    fn not_found(error: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, "M_NOT_FOUND", error)
    }

    /// The JSON body.
    pub fn body(&self) -> Value {
        json!({ "errcode": self.errcode, "error": self.error })
    }
}

impl From<BridgeError> for ApiError {
    fn from(e: BridgeError) -> Self {
        use connector_email::error::MailError;
        match e {
            BridgeError::Mail(MailError::BadCredentials) => Self::new(
                StatusCode::BAD_REQUEST,
                "M_BAD_CREDENTIALS",
                "the mail server rejected the login or password",
            ),
            BridgeError::Mail(MailError::Network(m)) => Self::new(
                StatusCode::BAD_GATEWAY,
                "M_NETWORK",
                format!("the mail server is not reachable: {m}"),
            ),
            BridgeError::Invalid(m) => Self::invalid(m),
            other => {
                tracing::error!(error = %other, "login failed");
                Self::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "M_UNKNOWN",
                    "internal error",
                )
            }
        }
    }
}

type Slot = Arc<OauthSlot>;

#[derive(Default)]
struct OauthSlot {
    notify: Notify,
    result: Mutex<Option<Result<Tokens, OAuthError>>>,
}

enum Stage {
    Credentials,
    Servers { address: String, password: String },
    OauthAddress,
    OauthWait { address: String, slot: Slot },
}

struct Session {
    owner: String,
    flow: String,
    stage: Stage,
    created: Instant,
}

/// Logins in progress.
#[derive(Default)]
pub struct Wizard {
    sessions: Mutex<HashMap<String, Session>>,
    /// OAuth `state` value to the session waiting for it.
    oauth_states: Mutex<HashMap<String, (String, Slot, OAuthKind)>>,
}

impl std::fmt::Debug for Wizard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Wizard").finish_non_exhaustive()
    }
}

fn random_id() -> String {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).expect("system randomness");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn field(kind: &str, id: &str, name: &str, description: &str) -> Value {
    json!({ "type": kind, "id": id, "name": name, "description": description })
}

fn user_input(login: &str, step: &str, instructions: &str, fields: Vec<Value>) -> Value {
    json!({
        "login_id": login,
        "type": "user_input",
        "step_id": step,
        "instructions": instructions,
        "user_input": { "fields": fields },
    })
}

fn credentials_step(login: &str) -> Value {
    user_input(
        login,
        STEP_CREDENTIALS,
        "Enter the address and an app password. Gmail, Yandex, Mail.ru and iCloud do not accept \
         the normal password: create an app password in the security settings of the account.",
        vec![
            field("email", "address", "Email address", ""),
            field("password", "app_password", "App password", ""),
        ],
    )
}

fn input<'a>(body: &'a Value, key: &str) -> &'a str {
    body[key].as_str().unwrap_or_default().trim()
}

impl Wizard {
    /// A wizard without sessions.
    pub fn new() -> Self {
        Self::default()
    }

    /// Flows offered to the user.
    pub fn flows(bridge: &Bridge) -> Value {
        let mut flows = vec![json!({
            "id": FLOW_APP_PASSWORD,
            "name": "App password",
            "description": "Log in with an address and an app password",
        })];
        let oauth = &bridge.settings.oauth;
        if oauth.client(OAuthKind::Google).is_some() {
            flows.push(json!({
                "id": FLOW_OAUTH_GOOGLE,
                "name": "Google",
                "description": "Sign in with Google",
            }));
        }
        if oauth.client(OAuthKind::Microsoft).is_some() {
            flows.push(json!({
                "id": FLOW_OAUTH_MICROSOFT,
                "name": "Microsoft",
                "description": "Sign in with Microsoft",
            }));
        }
        json!({ "flows": flows })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Session>> {
        self.sessions.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Starts a flow for a Matrix user.
    pub fn start(&self, bridge: &Bridge, owner: &str, flow: &str) -> Result<Value, ApiError> {
        let (stage, first) = match flow {
            FLOW_APP_PASSWORD => (Stage::Credentials, None),
            FLOW_OAUTH_GOOGLE | FLOW_OAUTH_MICROSOFT => {
                let kind = oauth_of(flow);
                if bridge.settings.oauth.client(kind).is_none() {
                    return Err(ApiError::not_found(
                        "this login method is not enabled on the server",
                    ));
                }
                (Stage::OauthAddress, Some(kind))
            }
            _ => return Err(ApiError::not_found(format!("unknown login flow {flow}"))),
        };
        let id = random_id();
        let step = match first {
            None => credentials_step(&id),
            Some(_) => user_input(
                &id,
                STEP_OAUTH_ADDRESS,
                "Enter the address of the account you will sign in to.",
                vec![field("email", "address", "Email address", "")],
            ),
        };
        let mut sessions = self.lock();
        sessions.retain(|_, s| s.created.elapsed() < SESSION_TTL);
        if sessions.len() >= MAX_SESSIONS {
            return Err(ApiError::new(
                StatusCode::TOO_MANY_REQUESTS,
                "M_LIMIT_EXCEEDED",
                "too many logins in progress, try again later",
            ));
        }
        sessions.insert(
            id,
            Session {
                owner: owner.to_owned(),
                flow: flow.to_owned(),
                stage,
                created: Instant::now(),
            },
        );
        Ok(step)
    }

    /// Answers a step. Errors keep the session so the user can correct the input.
    pub async fn step(
        &self,
        bridge: &Bridge,
        owner: &str,
        login: &str,
        step_id: &str,
        body: &Value,
    ) -> Result<Value, ApiError> {
        enum Todo {
            Credentials,
            Servers(String, String),
            OauthAddress,
            OauthWait(String, Slot),
        }
        let (todo, flow) = {
            let sessions = self.lock();
            let s = sessions
                .get(login)
                .filter(|s| s.owner == owner && s.created.elapsed() < SESSION_TTL)
                .ok_or_else(|| ApiError::not_found("unknown or expired login"))?;
            let todo = match (&s.stage, step_id) {
                (Stage::Credentials, STEP_CREDENTIALS) => Todo::Credentials,
                (Stage::Servers { address, password }, STEP_SERVERS) => {
                    Todo::Servers(address.clone(), password.clone())
                }
                (Stage::OauthAddress, STEP_OAUTH_ADDRESS) => Todo::OauthAddress,
                (Stage::OauthWait { address, slot }, STEP_OAUTH_WAIT) => {
                    Todo::OauthWait(address.clone(), slot.clone())
                }
                _ => return Err(ApiError::invalid("this is not the current step")),
            };
            (todo, s.flow.clone())
        };

        match todo {
            Todo::Credentials => {
                let address = input(body, "address");
                let password = body["app_password"].as_str().unwrap_or_default();
                if providers::domain_of(address).is_none() {
                    return Err(ApiError::invalid("the address looks wrong"));
                }
                if password.is_empty() || password.len() > 1024 {
                    return Err(ApiError::invalid("enter the password"));
                }
                match bridge.resolver.discover(address).await {
                    Ok(found) => {
                        self.finish_password(bridge, owner, login, address, password, &found)
                            .await
                    }
                    Err(DiscoverError::NotFound) => {
                        self.set_stage(
                            login,
                            Stage::Servers {
                                address: address.to_owned(),
                                password: password.to_owned(),
                            },
                        );
                        Ok(user_input(
                            login,
                            STEP_SERVERS,
                            "The mail servers could not be detected. Enter them, for example \
                             imap.example.org and smtp.example.org:587.",
                            vec![
                                field("domain", "imap_host", "IMAP server", ""),
                                field("domain", "smtp_host", "SMTP server", ""),
                            ],
                        ))
                    }
                    Err(e) => Err(discover_error(&e)),
                }
            }
            Todo::Servers(address, password) => {
                let (imap_host, imap_port) = discover::parse_host(input(body, "imap_host"), 993)
                    .ok_or_else(|| ApiError::invalid("the IMAP server looks wrong"))?;
                let (smtp_host, smtp_port) = discover::parse_host(input(body, "smtp_host"), 465)
                    .ok_or_else(|| ApiError::invalid("the SMTP server looks wrong"))?;
                let imap =
                    ServerConfig::new(imap_host, imap_port, connector_email::config::Security::Tls);
                let smtp =
                    ServerConfig::new(smtp_host, smtp_port, discover::smtp_security(smtp_port));
                bridge
                    .resolver
                    .check_manual(&imap, &smtp)
                    .await
                    .map_err(|e| discover_error(&e))?;
                let found = Discovered {
                    imap,
                    smtp,
                    provider: "generic".into(),
                    needs_app_password: false,
                    app_password_url: None,
                    oauth: None,
                };
                self.finish_password(bridge, owner, login, &address, &password, &found)
                    .await
            }
            Todo::OauthAddress => {
                let address = input(body, "address");
                let kind = oauth_of(&flow);
                let domain = providers::domain_of(address)
                    .ok_or_else(|| ApiError::invalid("the address looks wrong"))?;
                if providers::lookup(&domain).is_none_or(|p| p.oauth != Some(kind)) {
                    return Err(ApiError::invalid(
                        "this address does not belong to the chosen provider",
                    ));
                }
                let settings = &bridge.settings.oauth;
                let (Some(client), Some(redirect)) =
                    (settings.client(kind), settings.redirect_uri())
                else {
                    return Err(ApiError::not_found(
                        "this login method is not enabled on the server",
                    ));
                };
                let state = random_id();
                let slot: Slot = Arc::default();
                self.oauth_states
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(state.clone(), (login.to_owned(), slot.clone(), kind));
                let url = connector_email::oauth::authorization_url(
                    kind,
                    &client.client_id,
                    &redirect,
                    &state,
                    Some(address),
                );
                self.set_stage(
                    login,
                    Stage::OauthWait {
                        address: address.to_owned(),
                        slot,
                    },
                );
                Ok(json!({
                    "login_id": login,
                    "type": "cookies",
                    "step_id": STEP_OAUTH_WAIT,
                    "instructions": "Sign in in the browser, then come back.",
                    "cookies": { "url": url },
                }))
            }
            Todo::OauthWait(address, slot) => {
                let kind = oauth_of(&flow);
                let waited = tokio::time::timeout(OAUTH_WAIT, async {
                    loop {
                        let notified = slot.notify.notified();
                        if let Some(r) =
                            slot.result.lock().unwrap_or_else(|e| e.into_inner()).take()
                        {
                            return r;
                        }
                        notified.await;
                    }
                })
                .await;
                let tokens = match waited {
                    Err(_) => {
                        return Err(ApiError::new(
                            StatusCode::REQUEST_TIMEOUT,
                            "M_TIMEOUT",
                            "the sign-in was not finished yet",
                        ));
                    }
                    Ok(Err(OAuthError::Rejected)) => {
                        return Err(ApiError::new(
                            StatusCode::BAD_REQUEST,
                            "M_BAD_CREDENTIALS",
                            "the sign-in was refused",
                        ));
                    }
                    Ok(Err(e)) => {
                        return Err(ApiError::new(
                            StatusCode::BAD_GATEWAY,
                            "M_NETWORK",
                            e.to_string(),
                        ));
                    }
                    Ok(Ok(t)) => t,
                };
                let domain = providers::domain_of(&address).unwrap_or_default();
                let provider = providers::lookup(&domain)
                    .ok_or_else(|| ApiError::invalid("unknown provider"))?;
                let Some(refresh_token) = tokens.refresh_token else {
                    return Err(ApiError::new(
                        StatusCode::BAD_GATEWAY,
                        "M_NETWORK",
                        "the provider did not grant offline access",
                    ));
                };
                let creds = Credentials::Oauth {
                    access_token: tokens.access_token,
                    refresh_token,
                    expires_at_ms: most_types::TimestampMs::now().0
                        + tokens.expires_in.as_millis() as i64,
                };
                let record = bridge
                    .connect(
                        owner,
                        NewLogin {
                            address: address.clone(),
                            display_name: None,
                            imap: ServerSpec::from(&provider.imap),
                            smtp: ServerSpec::from(&provider.smtp),
                            auth: oauth::auth_kind(kind),
                            credentials: creds,
                        },
                    )
                    .await?;
                self.lock().remove(login);
                Ok(complete(login, &record.login_id, &record.address))
            }
        }
    }

    fn set_stage(&self, login: &str, stage: Stage) {
        if let Some(s) = self.lock().get_mut(login) {
            s.stage = stage;
        }
    }

    async fn finish_password(
        &self,
        bridge: &Bridge,
        owner: &str,
        login: &str,
        address: &str,
        password: &str,
        found: &Discovered,
    ) -> Result<Value, ApiError> {
        let result = bridge
            .connect(
                owner,
                NewLogin {
                    address: address.to_owned(),
                    display_name: None,
                    imap: ServerSpec::from(&found.imap),
                    smtp: ServerSpec::from(&found.smtp),
                    auth: AuthKind::Password,
                    credentials: Credentials::Password {
                        password: password.to_owned(),
                    },
                },
            )
            .await;
        match result {
            Ok(record) => {
                self.lock().remove(login);
                Ok(complete(login, &record.login_id, &record.address))
            }
            Err(BridgeError::Mail(connector_email::error::MailError::BadCredentials)) => {
                let mut text = "the mail server rejected the login or password".to_owned();
                if found.needs_app_password {
                    text.push_str(": this provider needs an app password, not the normal one");
                    if let Some(url) = &found.app_password_url {
                        text.push_str(&format!(". Create it here: {url}"));
                    }
                }
                Err(ApiError::new(
                    StatusCode::BAD_REQUEST,
                    "M_BAD_CREDENTIALS",
                    text,
                ))
            }
            Err(e) => Err(e.into()),
        }
    }

    /// Finishes an OAuth sign-in from the redirect. Returns a text for the browser page.
    pub async fn oauth_callback(
        &self,
        bridge: &Bridge,
        state: &str,
        code: Option<&str>,
        denied: bool,
    ) -> Result<(), String> {
        let entry = self
            .oauth_states
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(state);
        let Some((_, slot, kind)) = entry else {
            return Err("This sign-in link has expired. Start again in the app.".into());
        };
        let result = match (denied, code) {
            (false, Some(code)) => {
                oauth::exchange_code(&reqwest::Client::new(), &bridge.settings.oauth, kind, code)
                    .await
            }
            _ => Err(OAuthError::Rejected),
        };
        let ok = result.is_ok();
        *slot.result.lock().unwrap_or_else(|e| e.into_inner()) = Some(result);
        slot.notify.notify_one();
        if ok {
            Ok(())
        } else {
            Err(
                "The sign-in was not completed. You can close this tab and try again in the app."
                    .into(),
            )
        }
    }
}

fn oauth_of(flow: &str) -> OAuthKind {
    if flow == FLOW_OAUTH_MICROSOFT {
        OAuthKind::Microsoft
    } else {
        OAuthKind::Google
    }
}

fn discover_error(e: &DiscoverError) -> ApiError {
    match e {
        DiscoverError::BadAddress => ApiError::invalid("the address looks wrong"),
        DiscoverError::Private => ApiError::invalid("this server address is not allowed"),
        DiscoverError::NotFound => ApiError::invalid("the server could not be found"),
    }
}

fn complete(login: &str, login_id: &str, address: &str) -> Value {
    json!({
        "login_id": login,
        "type": "complete",
        "step_id": STEP_COMPLETE,
        "instructions": "",
        "complete": {
            "user_login_id": login_id,
            "user_login": {
                "id": login_id,
                "name": address,
                "profile": { "email": address, "name": address },
            },
        },
    })
}
