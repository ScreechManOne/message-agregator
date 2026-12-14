//! Chat export to Markdown, HTML and JSON (package 6).
//!
//! The renderers are pure functions of the messages, so exports are reproducible and checked
//! against snapshots. The HTML is self-contained, escapes everything and uses only the
//! project palette. Email HTML bodies are never embedded, only their plain text.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use most_types::{
    ExportFormat, ExportResult, Message, MessageBody, NoticeKind, ServiceKind, TimestampMs,
};
use serde::Serialize;

/// Errors of an export.
#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    /// Writing the file failed.
    #[error("cannot write the export: {0}")]
    Io(#[from] std::io::Error),
    /// JSON serialization failed.
    #[error("cannot serialize the export: {0}")]
    Json(#[from] serde_json::Error),
}

/// Facts about the exported conversation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ExportMeta {
    /// Conversation title.
    pub title: String,
    /// Service of the conversation.
    pub service: ServiceKind,
    /// When the export was made.
    pub exported_at: TimestampMs,
}

#[derive(Serialize)]
struct JsonExport<'a> {
    format_version: u32,
    #[serde(flatten)]
    meta: &'a ExportMeta,
    message_count: usize,
    messages: &'a [Message],
}

/// Renders the messages in the chosen format.
pub fn render(
    meta: &ExportMeta,
    messages: &[Message],
    format: ExportFormat,
) -> Result<String, ExportError> {
    Ok(match format {
        ExportFormat::Markdown => markdown(meta, messages),
        ExportFormat::Html => html(meta, messages),
        ExportFormat::Json => {
            let mut out = serde_json::to_string_pretty(&JsonExport {
                format_version: 1,
                meta,
                message_count: messages.len(),
                messages,
            })?;
            out.push('\n');
            out
        }
    })
}

/// File extension for a format.
pub fn extension(format: ExportFormat) -> &'static str {
    match format {
        ExportFormat::Markdown => "md",
        ExportFormat::Html => "html",
        ExportFormat::Json => "json",
    }
}

/// Renders the export and writes it into `dir`. An existing file is never overwritten:
/// a numeric suffix is added to the name instead.
pub fn export_to_dir(
    dir: &Path,
    meta: &ExportMeta,
    messages: &[Message],
    format: ExportFormat,
) -> Result<ExportResult, ExportError> {
    let content = render(meta, messages, format)?;
    std::fs::create_dir_all(dir)?;
    let stem = file_stem(&meta.title);
    let ext = extension(format);
    let mut path: PathBuf = dir.join(format!("{stem}.{ext}"));
    let mut n = 1;
    while path.exists() {
        n += 1;
        path = dir.join(format!("{stem}-{n}.{ext}"));
    }
    std::fs::write(&path, content)?;
    Ok(ExportResult {
        path: path.to_string_lossy().into_owned(),
        message_count: u32::try_from(messages.len()).unwrap_or(u32::MAX),
    })
}

fn file_stem(title: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' || c == ' ' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() {
        "chat".into()
    } else {
        trimmed.chars().take(80).collect()
    }
}

/// `2026-12-13 22:40 UTC`
fn format_time(t: TimestampMs) -> String {
    let secs = t.0.div_euclid(1000);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02} UTC",
        rem / 3600,
        rem % 3600 / 60
    )
}

fn sender_name(m: &Message) -> &str {
    if m.sender.is_self {
        "Вы"
    } else {
        &m.sender.display_name
    }
}

/// Lines of text of a message body (no markup).
fn body_lines(body: &MessageBody) -> Vec<String> {
    let lines = |s: &str| s.lines().map(str::to_owned).collect::<Vec<_>>();
    match body {
        MessageBody::Text { text } => lines(text),
        MessageBody::Email {
            subject,
            text,
            to,
            cc,
            attachments,
            ..
        } => {
            let mut out = Vec::new();
            if !subject.is_empty() {
                out.push(format!("Тема: {subject}"));
            }
            let list = |v: &[most_types::EmailAddress]| {
                v.iter()
                    .map(|a| a.address.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            if !to.is_empty() {
                out.push(format!("Кому: {}", list(to)));
            }
            if !cc.is_empty() {
                out.push(format!("Копия: {}", list(cc)));
            }
            out.extend(lines(text));
            for a in attachments {
                out.push(format!("Вложение: {}", a.name));
            }
            out
        }
        MessageBody::Image {
            attachment,
            caption,
        } => {
            let mut out = vec![format!("Изображение: {}", attachment.name)];
            out.extend(caption.iter().flat_map(|c| lines(c)));
            out
        }
        MessageBody::File {
            attachment,
            caption,
        } => {
            let mut out = vec![format!("Файл: {}", attachment.name)];
            out.extend(caption.iter().flat_map(|c| lines(c)));
            out
        }
        MessageBody::Video {
            attachment,
            caption,
            kind,
            ..
        } => {
            let label = match kind {
                most_types::VideoKind::Video => "Видео",
                most_types::VideoKind::Round => "Видеосообщение",
                most_types::VideoKind::Gif => "GIF",
            };
            let mut out = vec![format!("{label}: {}", attachment.name)];
            out.extend(caption.iter().flat_map(|c| lines(c)));
            out
        }
        MessageBody::Audio {
            attachment,
            caption,
        } => {
            let mut out = vec![format!("Аудио: {}", attachment.name)];
            out.extend(caption.iter().flat_map(|c| lines(c)));
            out
        }
        MessageBody::Voice { attachment, .. } => {
            vec![format!("Голосовое сообщение: {}", attachment.name)]
        }
        MessageBody::Notice { kind, text } => {
            let label = match kind {
                NoticeKind::IncomingCall => "Входящий звонок",
                NoticeKind::MissedCall => "Пропущенный звонок",
                NoticeKind::Info | NoticeKind::System => "Уведомление",
            };
            vec![format!("{label}: {text}")]
        }
    }
}

fn reactions_line(m: &Message) -> Option<String> {
    if m.reactions.is_empty() {
        return None;
    }
    Some(
        m.reactions
            .iter()
            .map(|r| format!("{} {}", r.emoji, r.count))
            .collect::<Vec<_>>()
            .join("  "),
    )
}

fn service_name(s: ServiceKind) -> String {
    serde_json::to_value(s)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

fn markdown(meta: &ExportMeta, messages: &[Message]) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "# {}\n", md_escape(&meta.title));
    let _ = writeln!(
        out,
        "Сервис: {} · Сообщений: {} · Выгрузка: {}\n",
        service_name(meta.service),
        messages.len(),
        format_time(meta.exported_at)
    );
    for m in messages {
        let _ = writeln!(
            out,
            "**{}** · {}\n",
            md_escape(sender_name(m)),
            format_time(m.timestamp)
        );
        for line in body_lines(&m.body) {
            // Two trailing spaces keep the line break inside the quote.
            let _ = writeln!(out, "> {}  ", md_escape(&line));
        }
        if let Some(r) = reactions_line(m) {
            let _ = writeln!(out, ">\n> {r}");
        }
        out.push('\n');
    }
    out
}

fn md_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(c, '\\' | '*' | '_' | '`' | '[' | ']' | '<' | '>') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn html_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

const HTML_STYLE: &str = "\
body{margin:0;padding:24px;background:#E7E5DF;color:#393E41;font-family:Inter,system-ui,sans-serif;line-height:1.5}\n\
main{max-width:720px;margin:0 auto}\n\
h1{margin:0 0 4px;font-size:22px}\n\
.meta{margin:0 0 24px;opacity:.7;font-size:13px}\n\
.msg{margin:0 0 12px;padding:10px 14px;background:#D3D0CB;border-radius:12px}\n\
.msg.self{border-left:4px solid #44BBA4}\n\
.who{font-size:13px;font-weight:600}\n\
.when{font-size:12px;opacity:.7;margin-left:8px;font-weight:400}\n\
.msg p{margin:4px 0 0;white-space:pre-wrap;overflow-wrap:anywhere}\n\
.react{margin-top:4px;font-size:13px;color:#44BBA4}\n";

fn html(meta: &ExportMeta, messages: &[Message]) -> String {
    let mut out = String::new();
    let title = html_escape(&meta.title);
    let _ = write!(
        out,
        "<!DOCTYPE html>\n<html lang=\"ru\">\n<head>\n<meta charset=\"utf-8\">\n<title>{title}</title>\n<style>\n{HTML_STYLE}</style>\n</head>\n<body>\n<main>\n<h1>{title}</h1>\n<p class=\"meta\">Сервис: {} · Сообщений: {} · Выгрузка: {}</p>\n",
        html_escape(&service_name(meta.service)),
        messages.len(),
        format_time(meta.exported_at)
    );
    for m in messages {
        let class = if m.sender.is_self { "msg self" } else { "msg" };
        let _ = write!(
            out,
            "<article class=\"{class}\">\n<div class=\"who\">{}<span class=\"when\">{}</span></div>\n<p>{}</p>\n",
            html_escape(sender_name(m)),
            format_time(m.timestamp),
            html_escape(&body_lines(&m.body).join("\n"))
        );
        if let Some(r) = reactions_line(m) {
            let _ = writeln!(out, "<div class=\"react\">{}</div>", html_escape(&r));
        }
        out.push_str("</article>\n");
    }
    out.push_str("</main>\n</body>\n</html>\n");
    out
}

#[cfg(test)]
mod tests;
