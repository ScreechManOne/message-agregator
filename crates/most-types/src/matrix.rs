//! Naming rules shared by the server and the client.

/// Matrix username of a Most account.
///
/// The Most API creates the Matrix user of an account from its email, lowercased and with the
/// characters Matrix forbids in a localpart escaped as `=xx` (hex), the convention bridges use:
/// `Ann@Example.org` becomes `ann=40example.org`. A value that already is a Matrix id
/// (`@user:server`) is used as it is.
pub fn matrix_username(email: &str) -> String {
    let email = email.trim();
    if email.starts_with('@') && email.contains(':') {
        return email.to_owned();
    }
    let mut out = String::with_capacity(email.len());
    for ch in email.to_lowercase().chars() {
        if ch.is_ascii_lowercase() || ch.is_ascii_digit() || matches!(ch, '.' | '_' | '-' | '/') {
            out.push(ch);
        } else {
            let mut buf = [0u8; 4];
            for byte in ch.encode_utf8(&mut buf).bytes() {
                out.push_str(&format!("={byte:02x}"));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn email_becomes_a_valid_localpart() {
        assert_eq!(matrix_username("Ann@Example.org"), "ann=40example.org");
        assert_eq!(matrix_username(" bob+tag@mail.ru "), "bob=2btag=40mail.ru");
    }

    #[test]
    fn plain_names_stay_and_unicode_is_escaped_bytewise() {
        assert_eq!(matrix_username("alice"), "alice");
        assert_eq!(matrix_username("я"), "=d1=8f");
    }

    #[test]
    fn matrix_ids_are_kept() {
        assert_eq!(matrix_username("@bob:example.org"), "@bob:example.org");
    }
}
