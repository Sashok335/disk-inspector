use crate::{review, store};
use std::{
    io::{Read, Seek, SeekFrom},
    path::Path,
};
use tauri::http::{Request, Response};

const TEXT_LIMIT: usize = 64 * 1024;
const CHUNK: u64 = 2 * 1024 * 1024;

#[derive(serde::Serialize)]
pub struct Snippet {
    text: String,
    truncated: bool,
}

pub fn text(database: &Path, scan: i64, id: i64) -> Result<Snippet, String> {
    let entry = store::report_file(database, scan, id).map_err(|e| e.to_string())?;
    let ext = entry
        .name
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if !matches!(
        ext.as_str(),
        "txt"
            | "md"
            | "log"
            | "csv"
            | "json"
            | "xml"
            | "toml"
            | "ini"
            | "yaml"
            | "yml"
            | "rs"
            | "ts"
            | "js"
            | "cs"
            | "py"
            | "css"
            | "html"
    ) {
        return Err("Для этого формата нет текстового просмотра.".into());
    }
    let file = review::open_local(&entry).ok_or("Не удалось открыть локальный файл.")?;
    let mut buffer = Vec::new();
    file.take(TEXT_LIMIT as u64 + 1)
        .read_to_end(&mut buffer)
        .map_err(|e| e.to_string())?;
    let truncated = buffer.len() > TEXT_LIMIT;
    buffer.truncate(TEXT_LIMIT);
    if buffer.contains(&0) {
        return Err("Поддерживается обычный текст в UTF-8.".into());
    }
    let valid = match std::str::from_utf8(&buffer) {
        Ok(v) => v,
        Err(e) if truncated && e.error_len().is_none() => {
            std::str::from_utf8(&buffer[..e.valid_up_to()]).unwrap()
        }
        Err(_) => return Err("Сохрани файл в UTF-8 для просмотра.".into()),
    };
    Ok(Snippet {
        text: valid.trim_start_matches('\u{feff}').to_owned(),
        truncated,
    })
}

fn range(header: &str, len: u64) -> Option<(u64, u64)> {
    let (a, b) = header.strip_prefix("bytes=")?.split_once('-')?;
    let first = if a.is_empty() {
        len.saturating_sub(b.parse().ok()?)
    } else {
        a.parse().ok()?
    };
    let last = if a.is_empty() || b.is_empty() {
        len.checked_sub(1)?
    } else {
        b.parse::<u64>().ok()?.min(len.checked_sub(1)?)
    };
    (first <= last).then_some((first, last.min(first.saturating_add(CHUNK - 1))))
}

// No path is accepted from a media URL. Resolve the two numeric report IDs,
// validate the file again, and serve a bounded byte range for WebView2 seeking.
pub fn video(database: &Path, req: &Request<Vec<u8>>) -> Option<Response<Vec<u8>>> {
    if !matches!(req.method().as_str(), "GET" | "HEAD") {
        return None;
    }
    let (scan, id) = req.uri().path().strip_prefix('/')?.split_once('-')?;
    let item = store::report_file(database, scan.parse().ok()?, id.parse().ok()?).ok()?;
    let mut file = review::open_local(&item)?;
    let mut header = [0; 12];
    file.read_exact(&mut header).ok()?;
    let mime = match item.name.rsplit('.').next()?.to_ascii_lowercase().as_str() {
        "mp4" | "m4v" | "mov" if &header[4..8] == b"ftyp" => "video/mp4",
        "webm" if header.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]) => "video/webm",
        _ => return None,
    };
    let len = item.logical_bytes;
    let builder = Response::builder()
        .header("Content-Type", mime)
        .header("Accept-Ranges", "bytes")
        .header("X-Content-Type-Options", "nosniff")
        .header("Cache-Control", "no-store");
    if req.method() == "HEAD" {
        return builder.header("Content-Length", len).body(vec![]).ok();
    }
    let requested = req.headers().get("range").map(|v| v.to_str().unwrap_or(""));
    let Some((a, b)) = range(requested.unwrap_or("bytes=0-"), len) else {
        return builder
            .status(416)
            .header("Content-Range", format!("bytes */{len}"))
            .body(vec![])
            .ok();
    };
    let mut data = vec![0; (b - a + 1) as usize];
    file.seek(SeekFrom::Start(a)).ok()?;
    file.read_exact(&mut data).ok()?;
    let builder = if requested.is_some() || len > CHUNK {
        builder
            .status(206)
            .header("Content-Range", format!("bytes {a}-{b}/{len}"))
    } else {
        builder.status(200)
    };
    builder.header("Content-Length", data.len()).body(data).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_ranges_and_invalid_offsets() {
        assert_eq!(range("bytes=0-", CHUNK * 8), Some((0, CHUNK - 1)));
        assert_eq!(range("bytes=11-20", 16), Some((11, 15)));
        assert_eq!(range("bytes=-12", 16), Some((4, 15)));
        assert_eq!(range("bytes=0-10,15-16", 32), None);
        assert_eq!(range("bytes=5-3", 32), None);
        assert_eq!(range("bytes=16-", 16), None);
    }
}
