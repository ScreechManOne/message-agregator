//! Safety check for theme CSS.
//!
//! A theme may restyle the app, but it must not load anything from the network, run code or
//! hide tricks behind CSS escapes. The check is deliberately strict and simple: when in doubt,
//! it refuses. The app applies the CSS through a single `<style>` element, so nothing else can
//! run, and the Tauri CSP (`default-src 'self'`) blocks remote loads a second time.
//!
//! Allowed: any selectors, properties and variables, `@media`, `@font-face`, `@keyframes`,
//! and `url(...)` that points to an inline `data:image/*` or `data:font/*` resource or to a
//! fragment (`url(#id)`).
//!
//! Refused: `@import`, `url()` to anything else (http, https, file, relative paths), `image-set()`,
//! `src()`, `expression()`, `-moz-binding`, `behavior`, `javascript:`, a `</` sequence, and any
//! backslash escape outside quoted strings (it could spell a forbidden word).

use crate::{Result, ThemeError};

/// Largest theme CSS accepted, in bytes.
pub const MAX_CSS_BYTES: usize = 512 * 1024;

fn refuse<T>(what: impl Into<String>) -> Result<T> {
    Err(ThemeError::Css(what.into()))
}

/// Removes comments (each becomes one space, as in the CSS tokenizer) and rejects backslashes
/// outside strings. Strings are kept as they are.
fn strip_comments(css: &str) -> Result<String> {
    let mut out = String::with_capacity(css.len());
    let mut chars = css.chars().peekable();
    let mut quote: Option<char> = None;
    while let Some(c) = chars.next() {
        match quote {
            Some(q) => {
                out.push(c);
                if c == '\\' {
                    if let Some(n) = chars.next() {
                        out.push(n);
                    }
                } else if c == q {
                    quote = None;
                }
            }
            None => match c {
                '"' | '\'' => {
                    quote = Some(c);
                    out.push(c);
                }
                '\\' => return refuse("backslash escapes outside strings are not allowed"),
                '/' if chars.peek() == Some(&'*') => {
                    chars.next();
                    let mut closed = false;
                    let mut prev = '\0';
                    for n in chars.by_ref() {
                        if prev == '*' && n == '/' {
                            closed = true;
                            break;
                        }
                        prev = n;
                    }
                    if !closed {
                        return refuse("unterminated comment");
                    }
                    out.push(' ');
                }
                _ => out.push(c),
            },
        }
    }
    if quote.is_some() {
        return refuse("unterminated string");
    }
    Ok(out)
}

/// Checks one `url(...)` argument.
fn check_url(arg: &str) -> Result<()> {
    if arg.contains('\\') {
        return refuse("escapes inside url() are not allowed");
    }
    let a = arg.trim().to_ascii_lowercase();
    let ok = a.starts_with("data:image/")
        || a.starts_with("data:font/")
        || a.starts_with("data:application/font")
        || a.starts_with("data:application/x-font")
        || a.starts_with('#');
    if ok {
        Ok(())
    } else {
        refuse(
            "url() may only point to inline data:image, data:font or #fragment, never to a network or file address",
        )
    }
}

/// Checks theme CSS. `Ok` means it is safe to apply.
pub fn check(css: &str) -> Result<()> {
    if css.len() > MAX_CSS_BYTES {
        return refuse(format!(
            "theme.css is larger than {} KB",
            MAX_CSS_BYTES / 1024
        ));
    }
    if css.contains('\0') {
        return refuse("NUL character");
    }
    let text = strip_comments(css)?;
    // `scroll-behavior` is a normal property; the old IE `behavior` is not.
    let lower = text
        .to_ascii_lowercase()
        .replace("scroll-behavior", "scroll-b");

    for (needle, why) in [
        ("@import", "@import is not allowed"),
        ("image-set(", "image-set() is not allowed"),
        ("src(", "src() is not allowed"),
        ("expression(", "expression() is not allowed"),
        ("-moz-binding", "-moz-binding is not allowed"),
        ("behavior", "behavior is not allowed"),
        ("javascript:", "javascript: is not allowed"),
        ("vbscript:", "vbscript: is not allowed"),
        ("</", "</ is not allowed"),
    ] {
        if lower.contains(needle) {
            return refuse(why);
        }
    }

    // `lower` and `text` differ in length only because of the replace above, so scan `lower`
    // for both the position and the argument.
    let mut offset = 0;
    while let Some(i) = lower[offset..].find("url(") {
        let start = offset + i + 4;
        let tail = lower[start..].trim_start();
        let arg = match tail.chars().next() {
            Some(q @ ('"' | '\'')) => match tail[1..].find(q) {
                Some(end) => &tail[1..1 + end],
                None => return refuse("unterminated string in url()"),
            },
            _ => match tail.find(')') {
                Some(end) => &tail[..end],
                None => return refuse("unterminated url()"),
            },
        };
        check_url(arg)?;
        offset = start;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_normal_theme_css() {
        let css = r#"
            :root { --accent: #ff6600; --radius: 4px; }
            :root[data-theme="dark"] { --bg-app: #111; }
            html { scroll-behavior: smooth; }
            .bubble { content: "\201C"; }
            /* a comment with url(http://example.com) inside */
            .logo { background: url("data:image/svg+xml;utf8,<svg xmlns='http://www.w3.org/2000/svg'/>"); }
            @font-face { font-family: X; src: url(data:font/woff2;base64,AAAA) format("woff2"); }
            .f { filter: url(#blur); }
        "#;
        assert!(check(css).is_ok(), "{:?}", check(css));
    }

    #[test]
    fn refuses_network_and_code() {
        for bad in [
            "@import url(https://evil.example/x.css);",
            "@IMPORT 'x.css';",
            "a { background: url(https://evil.example/p.png) }",
            "a { background: URL( 'http://evil.example/p.png' ) }",
            "a { background: url(//evil.example/p.png) }",
            "a { background: url(file:///C:/secret.png) }",
            "a { background: url(relative.png) }",
            "a { cursor: url(x.cur), auto }",
            "a { background: image-set('x.png' 1x) }",
            "a { width: expression(alert(1)) }",
            "a { -moz-binding: url(x.xml#y) }",
            "a { behavior: url(x.htc) }",
            "a { background: url(javascript:alert(1)) }",
            "</style><script>alert(1)</script>",
            "@\\69mport 'x.css';",
            "a { background: u\\72l(http://evil.example) }",
            "a { background: url(\"ht\\74tp://evil.example\") }",
            "a { color: red; /* unterminated",
            "a { content: \"unterminated }",
        ] {
            assert!(check(bad).is_err(), "must refuse: {bad}");
        }
    }

    #[test]
    fn comments_do_not_hide_tokens() {
        assert!(check("@im/**/port 'x.css';").is_ok()); // not an @import for the browser either
        assert!(check("a { background: ur/**/l(http://evil.example) }").is_ok()); // not a url token
        assert!(check("a { background: url(/**/https://evil.example) }").is_err());
    }

    #[test]
    fn size_limit() {
        let big = "a{}".repeat(MAX_CSS_BYTES);
        assert!(check(&big).is_err());
    }
}
