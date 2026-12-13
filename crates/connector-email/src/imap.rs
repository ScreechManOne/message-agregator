//! IMAP connection: TLS, login and fetching of new messages.

use std::fmt::Debug;
use std::sync::Arc;
use std::time::Duration;

use async_imap::{Authenticator, Session};
use futures::TryStreamExt;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_rustls::rustls::pki_types::ServerName;
use tokio_rustls::rustls::{ClientConfig, RootCertStore};

use crate::config::{Auth, MailboxConfig, Security, ServerConfig};
use crate::error::MailError;
use crate::oauth::xoauth2_response;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);

/// Any transport the IMAP client can run on.
pub trait Io: AsyncRead + AsyncWrite + Unpin + Send + Debug {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send + Debug> Io for T {}

/// Boxed transport, so TLS and plain connections share one session type.
pub type BoxedIo = Box<dyn Io>;

/// A logged-in IMAP session.
pub type ImapSession = Session<BoxedIo>;

fn net(e: impl std::fmt::Display) -> MailError {
    MailError::Network(e.to_string())
}

/// Opens a TCP connection and wraps it in TLS when the config asks for it.
pub(crate) async fn open_stream(server: &ServerConfig) -> Result<BoxedIo, MailError> {
    let tcp = tokio::time::timeout(
        CONNECT_TIMEOUT,
        TcpStream::connect((server.host.as_str(), server.port)),
    )
    .await
    .map_err(|_| MailError::Network("connection timed out".into()))?
    .map_err(net)?;
    match server.security {
        Security::Plain => Ok(Box::new(tcp)),
        Security::Tls => {
            let mut roots = RootCertStore::empty();
            roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
            let provider = Arc::new(tokio_rustls::rustls::crypto::aws_lc_rs::default_provider());
            let cfg = ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .map_err(net)?
                .with_root_certificates(roots)
                .with_no_client_auth();
            let name = ServerName::try_from(server.host.clone()).map_err(net)?;
            let tls = TlsConnector::from(Arc::new(cfg))
                .connect(name, tcp)
                .await
                .map_err(net)?;
            Ok(Box::new(tls))
        }
        Security::StartTls => Err(MailError::InvalidInput(
            "STARTTLS is not supported for IMAP, use TLS on port 993".into(),
        )),
    }
}

struct XOAuth2(String);

impl Authenticator for XOAuth2 {
    type Response = String;
    fn process(&mut self, _challenge: &[u8]) -> String {
        self.0.clone()
    }
}

/// Connects and logs in. A rejected login is [`MailError::BadCredentials`].
pub async fn connect(cfg: &MailboxConfig) -> Result<ImapSession, MailError> {
    let stream = open_stream(&cfg.imap).await?;
    let mut client = async_imap::Client::new(stream);
    // Greeting.
    client
        .read_response()
        .await
        .map_err(net)?
        .ok_or_else(|| MailError::Network("server closed the connection".into()))?;
    let result = match &cfg.auth {
        Auth::Password { user, password } => client.login(user, password.expose()).await,
        Auth::XOAuth2 { user, access_token } => {
            client
                .authenticate(
                    "XOAUTH2",
                    XOAuth2(xoauth2_response(user, access_token.expose())),
                )
                .await
        }
    };
    result.map_err(|(e, _)| match e {
        async_imap::error::Error::No(_) | async_imap::error::Error::Bad(_) => {
            MailError::BadCredentials
        }
        other => net(other),
    })
}

/// A message fetched from the server.
#[derive(Debug, Clone)]
pub struct FetchedMail {
    /// IMAP UID inside the folder.
    pub uid: u32,
    /// Raw RFC 5322 bytes.
    pub raw: Vec<u8>,
}

/// Position in a folder after `SELECT`.
#[derive(Debug, Clone, Copy)]
pub struct FolderState {
    /// `UIDVALIDITY`: when it changes, saved UIDs are void.
    pub uid_validity: u32,
    /// The UID the next arriving message will get.
    pub uid_next: u32,
}

/// Selects the folder and returns its state.
pub async fn select(session: &mut ImapSession, folder: &str) -> Result<FolderState, MailError> {
    let mb = session.select(folder).await.map_err(net)?;
    Ok(FolderState {
        uid_validity: mb.uid_validity.unwrap_or(0),
        uid_next: mb.uid_next.unwrap_or(1),
    })
}

/// UIDs of the `limit` newest messages in the selected folder, oldest first.
pub async fn latest_uids(session: &mut ImapSession, limit: usize) -> Result<Vec<u32>, MailError> {
    let mut uids: Vec<u32> = session
        .uid_search("ALL")
        .await
        .map_err(net)?
        .into_iter()
        .collect();
    uids.sort_unstable();
    let skip = uids.len().saturating_sub(limit);
    Ok(uids.split_off(skip))
}

/// Fetches the given UIDs (or a `n:*` range) in full, in UID order.
pub async fn fetch(
    session: &mut ImapSession,
    uid_set: &str,
    min_uid: u32,
) -> Result<Vec<FetchedMail>, MailError> {
    let stream = session
        .uid_fetch(uid_set, "(UID BODY.PEEK[])")
        .await
        .map_err(net)?;
    let fetches: Vec<_> = stream.try_collect().await.map_err(net)?;
    let mut out: Vec<FetchedMail> = fetches
        .iter()
        .filter_map(|f| {
            let uid = f.uid?;
            // `n:*` always returns the newest message even when its UID is below `n`.
            (uid >= min_uid).then(|| FetchedMail {
                uid,
                raw: f.body().map(<[u8]>::to_vec).unwrap_or_default(),
            })
        })
        .collect();
    out.sort_by_key(|m| m.uid);
    Ok(out)
}
