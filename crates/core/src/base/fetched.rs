//! A file kept from the web, with the tag its server gave it in a file beside it, so that asking
//! whether it changed downloads nothing.

use crate::base::{atomic_file, watch, web};
use std::path::{Path, PathBuf};
use ureq::http::{Response, StatusCode, header};

/// What is kept may be derived from what was fetched, and another version derives it otherwise.
const VERSION: &str = env!("CARGO_PKG_VERSION");

fn tag_file(file: &Path) -> PathBuf {
    let mut name = file.as_os_str().to_owned();
    name.push(".tag");
    name.into()
}

/// Called once `file` is written: a tag beside an older file would keep it for good.
pub(crate) fn remember<T>(answer: &Response<T>, url: &str, file: &Path) {
    let tag = answer.headers().get(header::ETAG);
    let kept = match tag.and_then(|tag| tag.to_str().ok()) {
        Some(tag) => {
            atomic_file::write(&tag_file(file), format!("{VERSION}\n{url}\n{tag}")).is_ok()
        }
        None => false,
    };
    if !kept {
        let _ = std::fs::remove_file(tag_file(file));
    }
}

/// Whether the server still has what `file` was made from; false when it cannot be told.
pub fn still_current(file: &Path) -> bool {
    let kept = std::fs::read_to_string(tag_file(file)).unwrap_or_default();
    let mut lines = kept.lines();
    let (Some(VERSION), Some(url), Some(tag)) = (lines.next(), lines.next(), lines.next()) else {
        return false;
    };
    let answer = web::agent(web::ANSWER)
        .head(url)
        .header(header::IF_NONE_MATCH, tag)
        .call();
    let same = file.exists() && answer.is_ok_and(|a| a.status() == StatusCode::NOT_MODIFIED);
    if same {
        let _ = atomic_file::write(&tag_file(file), &kept);
    }
    same
}

/// Milliseconds since 1970 when `file` was last fetched or found unchanged, or 0 without one.
pub fn checked_at(file: &Path) -> u64 {
    match watch::changed_at(file) {
        0 => 0,
        fetched => fetched.max(watch::changed_at(&tag_file(file))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};

    /// Answers one request after another, 304 to the one that names `"now"`.
    fn server(requests: usize) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/list", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for _ in 0..requests {
                let (mut stream, _) = listener.accept().unwrap();
                let head: Vec<String> = BufReader::new(stream.try_clone().unwrap())
                    .lines()
                    .map_while(Result::ok)
                    .take_while(|line| !line.is_empty())
                    .collect();
                let same = head.iter().any(|l| {
                    l.to_lowercase().starts_with("if-none-match") && l.contains("\"now\"")
                });
                let status = if same { "304 Not Modified" } else { "200 OK" };
                let answer = format!(
                    "HTTP/1.1 {status}\r\nETag: \"now\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                stream.write_all(answer.as_bytes()).unwrap();
            }
        });
        url
    }

    #[test]
    fn a_file_is_current_until_its_server_has_another() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("list.json");
        let url = server(3);
        assert_eq!(checked_at(&file), 0);
        std::fs::write(&file, "{}").unwrap();
        assert!(!still_current(&file), "no tag kept yet");

        let answer = web::agent(web::ANSWER).get(&url).call().unwrap();
        remember(&answer, &url, &file);
        let long_ago = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1000);
        for path in [file.clone(), tag_file(&file)] {
            let opened = std::fs::File::options().write(true).open(path).unwrap();
            opened.set_modified(long_ago).unwrap();
        }
        assert_eq!(checked_at(&file), 1_000_000);
        assert!(still_current(&file));
        assert!(checked_at(&file) > 1_000_000);
        assert_eq!(watch::changed_at(&file), 1_000_000);

        std::fs::write(tag_file(&file), format!("{VERSION}\n{url}\n\"before\"")).unwrap();
        assert!(!still_current(&file));
        std::fs::write(tag_file(&file), format!("0.0.0\n{url}\n\"now\"")).unwrap();
        assert!(!still_current(&file), "kept by another version");
    }
}
