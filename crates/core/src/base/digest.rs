//! FNV-1a, 64 bits: the same on every build and system, unlike `DefaultHasher`.

use std::io::Read;
use std::path::Path;

const START: u64 = 0xcbf2_9ce4_8422_2325;
const PRIME: u64 = 0x0100_0000_01b3;

fn fold(from: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(from, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(PRIME)
    })
}

pub fn of_bytes(bytes: &[u8]) -> u64 {
    fold(START, bytes)
}

pub fn of_file(path: &Path) -> std::io::Result<u64> {
    let mut file = std::fs::File::open(path)?;
    let (mut hash, mut buffer) = (START, vec![0u8; 1 << 16]);
    loop {
        match file.read(&mut buffer)? {
            0 => return Ok(hash),
            read => hash = fold(hash, &buffer[..read]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digest_of_the_same_bytes_is_the_same_and_known() {
        assert_eq!(of_bytes(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(of_bytes(b"a"), 0xaf63_dc4c_8601_ec8c);
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("a");
        std::fs::write(&file, vec![7u8; 200_000]).unwrap();
        assert_eq!(of_file(&file).unwrap(), of_bytes(&vec![7u8; 200_000]));
    }
}
