//! Matrix user ids of ghosts and the bot.

/// Escapes an email address into a Matrix localpart suffix: lower case, characters outside
/// `a-z0-9._-` as `=xx` (hex of the byte), the same scheme `most-core` uses for user names.
pub fn escape_address(address: &str) -> String {
    let mut out = String::new();
    for b in address.trim().to_ascii_lowercase().bytes() {
        match b {
            b'a'..=b'z' | b'0'..=b'9' | b'.' | b'_' | b'-' => out.push(b as char),
            other => out.push_str(&format!("={other:02x}")),
        }
    }
    out
}

/// Reverses [`escape_address`]. `None` when the text is not a valid escape.
pub fn unescape_address(escaped: &str) -> Option<String> {
    let bytes = escaped.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'=' {
            let hex = escaped.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Naming of the bridge's own Matrix users.
#[derive(Debug, Clone)]
pub struct Naming {
    /// Server name, for example `example.org`.
    pub domain: String,
    /// Localpart of the bot, `emailbot`.
    pub bot_localpart: String,
    /// Prefix of ghost localparts, `email_`.
    pub ghost_prefix: String,
}

impl Naming {
    /// Default naming for a server.
    pub fn new(domain: impl Into<String>) -> Self {
        Self {
            domain: domain.into(),
            bot_localpart: "emailbot".into(),
            ghost_prefix: "email_".into(),
        }
    }

    /// `@emailbot:domain`.
    pub fn bot(&self) -> String {
        format!("@{}:{}", self.bot_localpart, self.domain)
    }

    /// Localpart of the ghost of an address.
    pub fn ghost_localpart(&self, address: &str) -> String {
        format!("{}{}", self.ghost_prefix, escape_address(address))
    }

    /// Full user id of the ghost of an address.
    pub fn ghost(&self, address: &str) -> String {
        format!("@{}:{}", self.ghost_localpart(address), self.domain)
    }

    /// Whether `user` is the bot or one of our ghosts.
    pub fn is_ours(&self, user: &str) -> bool {
        let Some((local, domain)) = user.strip_prefix('@').and_then(|u| u.split_once(':')) else {
            return false;
        };
        domain == self.domain
            && (local == self.bot_localpart || local.starts_with(&self.ghost_prefix))
    }

    /// The server name of a user id.
    pub fn domain_of(user: &str) -> Option<&str> {
        user.strip_prefix('@')?.split_once(':').map(|(_, d)| d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_like_the_core() {
        assert_eq!(escape_address("Ann@X.org"), "ann=40x.org");
        assert_eq!(escape_address("a+b@x.org"), "a=2bb=40x.org");
    }

    #[test]
    fn roundtrip() {
        for a in ["ann@x.org", "a+b@x.org", "иван@пример.рф"] {
            let lower = a.to_lowercase();
            assert_eq!(unescape_address(&escape_address(a)).unwrap(), lower);
        }
        assert!(unescape_address("=zz").is_none());
        assert!(unescape_address("=4").is_none());
    }

    #[test]
    fn naming() {
        let n = Naming::new("example.org");
        assert_eq!(n.bot(), "@emailbot:example.org");
        assert_eq!(n.ghost("Ann@x.org"), "@email_ann=40x.org:example.org");
        assert!(n.is_ours("@emailbot:example.org"));
        assert!(n.is_ours("@email_ann=40x.org:example.org"));
        assert!(!n.is_ours("@alice:example.org"));
        assert!(!n.is_ours("@email_x:other.org"));
    }
}
