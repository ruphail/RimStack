//! A file's text as editors save it: UTF-8 with or without a byte order mark, or UTF-16 with
//! one, which Windows' Notepad writes as "Unicode" and the game's .NET reader takes.

use std::borrow::Cow;
use std::path::Path;

pub fn decoded(bytes: &[u8]) -> Option<Cow<'_, str>> {
    let utf16 = |rest: &[u8], unit: fn([u8; 2]) -> u16| {
        let (pairs, []) = rest.as_chunks::<2>() else {
            return None;
        };
        let units = pairs.iter().map(|&pair| unit(pair));
        let text: Result<String, _> = char::decode_utf16(units).collect();
        text.ok().map(Cow::Owned)
    };
    match bytes {
        [0xEF, 0xBB, 0xBF, rest @ ..] => std::str::from_utf8(rest).ok().map(Cow::Borrowed),
        [0xFF, 0xFE, rest @ ..] => utf16(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => utf16(rest, u16::from_be_bytes),
        _ => std::str::from_utf8(bytes).ok().map(Cow::Borrowed),
    }
}

/// `None` when the file cannot be read or is in neither encoding.
pub fn read(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    match String::from_utf8(bytes) {
        Ok(mut text) => {
            if text.starts_with('\u{feff}') {
                text.drain(..'\u{feff}'.len_utf8());
            }
            Some(text)
        }
        Err(not_utf8) => decoded(not_utf8.as_bytes()).map(Cow::into_owned),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf16_either_way_round_and_utf8_with_its_mark_read_alike() {
        let xml = "<a>é</a>";
        let mut le = vec![0xFF, 0xFE];
        le.extend(xml.encode_utf16().flat_map(u16::to_le_bytes));
        let mut be = vec![0xFE, 0xFF];
        be.extend(xml.encode_utf16().flat_map(u16::to_be_bytes));
        let marked = [&[0xEF, 0xBB, 0xBF][..], xml.as_bytes()].concat();
        for bytes in [le, be, marked, xml.as_bytes().to_vec()] {
            assert_eq!(decoded(&bytes).as_deref(), Some(xml));
            let tmp = tempfile::NamedTempFile::new().unwrap();
            std::fs::write(tmp.path(), &bytes).unwrap();
            assert_eq!(read(tmp.path()).as_deref(), Some(xml));
        }
        assert_eq!(decoded(&[0xFF, 0xFE, 0x3C]), None);
        assert_eq!(decoded(&[0xC3]), None);
    }
}
