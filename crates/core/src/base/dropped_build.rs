//! A new build of RimStack left in its data folder, under `update`, as the fork's workflow
//! makes one: `build.txt` (its commit, and the program's SHA-256 and size) beside
//! `rimstack.zip` (the program alone). At its next start RimStack checks it and puts it in
//! place of itself, keeping the program it replaced beside it as `rimstack-previous.exe`;
//! the new program is then started and the old one ends. Whoever builds RimStack can so put
//! a new build on a computer without anyone there running an installer. A `settings.txt`
//! left there (`name=value` lines) is kept as the Settings page keeps a setting.

use crate::base::error::{Error, Kind, Sentence};
use crate::base::zipnames::{self, ENTRY, read_at, u16_at, u32_at};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

const BUILD: &str = "build.txt";
const PROGRAM: &str = "rimstack.zip";
const SETTINGS: &str = "settings.txt";
const LOCAL: u32 = 0x0403_4b50;
/// Unpacked at most this much before the size is known to be right.
const LONGEST: usize = 256 << 20;

/// What `build.txt` says of the build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Build {
    pub commit: String,
    pub sha256: String,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Taken {
    /// No build was left.
    Nothing,
    /// The build left is the one running: it is taken away.
    Running,
    /// The build left took the running program's place.
    Installed(Build),
}

/// The folder a new build is left in.
pub fn folder(data_dir: &Path) -> PathBuf {
    data_dir.join("update")
}

fn pairs(text: &str) -> impl Iterator<Item = (&str, &str)> {
    text.lines().filter_map(|line| {
        let (name, value) = line.split_once('=')?;
        Some((name.trim(), value.trim()))
    })
}

/// What the folder's `build.txt` says, where it says all of it.
pub fn read(folder: &Path) -> Option<Build> {
    let text = std::fs::read_to_string(folder.join(BUILD)).ok()?;
    let (mut commit, mut sha256, mut size) = (None, None, None);
    for (name, value) in pairs(&text) {
        match name {
            "commit" => commit = Some(value.to_string()),
            "sha256" => sha256 = Some(value.to_ascii_lowercase()),
            "size" => size = value.parse::<u64>().ok(),
            _ => {}
        }
    }
    let hex = |text: &str| !text.is_empty() && text.chars().all(|c| c.is_ascii_hexdigit());
    let (commit, sha256, size) = (commit?, sha256?, size?);
    (hex(&commit) && sha256.len() == 64 && hex(&sha256)).then_some(Build {
        commit,
        sha256,
        size,
    })
}

fn wrong(what: String) -> Error {
    Error::new(Kind::Format, Sentence::from(what))
}

/// The one file a zip holds, unpacked: its name and its bytes. A zip holding more than one,
/// or packed other than stored or deflated, is refused.
pub fn only_file(path: &Path) -> Result<(String, Vec<u8>), Error> {
    let opened = std::fs::File::open(path).map_err(|e| Error::file(path, e))?;
    let mut file = std::io::BufReader::new(opened);
    only_file_in(&mut file).map_err(|e| wrong(format!("{}: {e}", path.display())))
}

fn only_file_in(file: &mut (impl Read + Seek)) -> std::io::Result<(String, Vec<u8>)> {
    let damaged = zipnames::damaged;
    let length = file.seek(SeekFrom::End(0))?;
    let (offset, size) = zipnames::directory(file, length)?;
    if offset.checked_add(size).is_none_or(|end| end > length) {
        return Err(damaged("central directory past the end"));
    }
    let listed = read_at(file, offset, size)?;
    if u32_at(&listed, 0) != Some(u64::from(ENTRY)) {
        return Err(damaged("no file in it"));
    }
    let short = || damaged("directory entry");
    let field16 = |at| u16_at(&listed, at).ok_or_else(short);
    let field32 = |at| u32_at(&listed, at).ok_or_else(short);
    let (method, packed, unpacked) = (field16(10)?, field32(20)?, field32(24)?);
    let name_len = field16(28)? as usize;
    let rest = field16(30)? as usize + field16(32)? as usize;
    let local_at = field32(42)?;
    let name = listed.get(46..46 + name_len).ok_or_else(short)?;
    let name = String::from_utf8_lossy(name).into_owned();
    if u32_at(&listed, 46 + name_len + rest) == Some(u64::from(ENTRY)) {
        return Err(damaged("more than one file in it"));
    }
    if packed == 0xFFFF_FFFF || unpacked == 0xFFFF_FFFF {
        return Err(damaged("zip64 sizes"));
    }
    let local = read_at(file, local_at, 30)?;
    if u32_at(&local, 0) != Some(u64::from(LOCAL)) {
        return Err(damaged("local header"));
    }
    let skip = u16_at(&local, 26).unwrap_or(0) + u16_at(&local, 28).unwrap_or(0);
    let data = read_at(file, local_at + 30 + skip, packed)?;
    let bytes = match method {
        0 => data,
        8 => {
            let mut bytes = Vec::with_capacity((unpacked as usize).min(LONGEST));
            flate2::read::DeflateDecoder::new(data.as_slice())
                .take(unpacked.min(LONGEST as u64) + 1)
                .read_to_end(&mut bytes)?;
            bytes
        }
        _ => return Err(damaged("packed in a way RimStack does not unpack")),
    };
    match bytes.len() as u64 == unpacked {
        true => Ok((name, bytes)),
        false => Err(damaged("its file is not the size it says")),
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    let sum = ring::digest::digest(&ring::digest::SHA256, bytes);
    sum.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

/// `program` with `-<what>` after its stem, as `rimstack-previous.exe`.
fn beside(program: &Path, what: &str) -> PathBuf {
    let stem = program
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let name = match program.extension() {
        Some(ext) => format!("{stem}-{what}.{}", ext.to_string_lossy()),
        None => format!("{stem}-{what}"),
    };
    program.with_file_name(name)
}

/// Puts the build left in `folder` in place of `program`, the running program, whose commit
/// is `running`, unless that build is the one running. What was left is taken away once it
/// is in place or found wrong; one that could not be put in place for want of access to a
/// file stays, to be tried again at the next start.
pub fn take(folder: &Path, program: &Path, running: &str) -> Result<Taken, Error> {
    let Some(build) = read(folder) else {
        return Ok(Taken::Nothing);
    };
    let same =
        |a: &str, b: &str| !a.is_empty() && !b.is_empty() && (a.starts_with(b) || b.starts_with(a));
    if same(&build.commit, running) {
        clear(folder);
        return Ok(Taken::Running);
    }
    match put_in_place(folder, program, &build) {
        Ok(()) => {
            clear(folder);
            Ok(Taken::Installed(build))
        }
        Err(problem) => {
            if problem.kind() == Kind::Format {
                clear(folder);
            }
            Err(problem)
        }
    }
}

fn clear(folder: &Path) {
    for name in [BUILD, PROGRAM] {
        let _ = std::fs::remove_file(folder.join(name));
    }
}

fn put_in_place(folder: &Path, program: &Path, build: &Build) -> Result<(), Error> {
    let (name, bytes) = only_file(&folder.join(PROGRAM))?;
    let expected = program
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    if !name.eq_ignore_ascii_case(&expected) {
        return Err(wrong(format!("{PROGRAM} holds {name}, not {expected}")));
    }
    if bytes.len() as u64 != build.size {
        return Err(wrong(format!(
            "{name} is {} bytes, not the {} that {BUILD} says",
            bytes.len(),
            build.size
        )));
    }
    let sum = sha256_hex(&bytes);
    if sum != build.sha256 {
        return Err(wrong(format!(
            "{name}'s SHA-256 is {sum}, not the {} that {BUILD} says",
            build.sha256
        )));
    }
    let new = beside(program, "new");
    let previous = beside(program, "previous");
    std::fs::write(&new, &bytes).map_err(|e| Error::file(&new, e))?;
    let undo = |problem: Error| {
        let _ = std::fs::remove_file(&new);
        problem
    };
    match std::fs::remove_file(&previous) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(undo(Error::file(&previous, e))),
    }
    // Windows lets a running program be renamed, never written over.
    std::fs::rename(program, &previous).map_err(|e| undo(Error::file(program, e)))?;
    if let Err(e) = std::fs::rename(&new, program) {
        let _ = std::fs::rename(&previous, program);
        return Err(undo(Error::file(program, e)));
    }
    Ok(())
}

/// The `name=value` lines of a `settings.txt` left in `folder`, which is taken away once read.
pub fn take_settings(folder: &Path) -> Vec<(String, String)> {
    let file = folder.join(SETTINGS);
    let Ok(text) = std::fs::read_to_string(&file) else {
        return Vec::new();
    };
    let _ = std::fs::remove_file(&file);
    pairs(&text)
        .filter(|(name, _)| !name.is_empty())
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// A zip of one file, stored or deflated, as PowerShell's Compress-Archive writes one.
    fn zip_of(entries: &[(&str, &[u8])], deflated: bool) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut listed = Vec::new();
        for (name, content) in entries {
            let data = match deflated {
                false => content.to_vec(),
                true => {
                    let mut packer = flate2::write::DeflateEncoder::new(
                        Vec::new(),
                        flate2::Compression::default(),
                    );
                    packer.write_all(content).unwrap();
                    packer.finish().unwrap()
                }
            };
            let method: u16 = if deflated { 8 } else { 0 };
            let local_at = bytes.len() as u32;
            bytes.extend(LOCAL.to_le_bytes());
            bytes.extend(20u16.to_le_bytes());
            bytes.extend(0u16.to_le_bytes());
            bytes.extend(method.to_le_bytes());
            bytes.extend([0u8; 8]);
            bytes.extend((data.len() as u32).to_le_bytes());
            bytes.extend((content.len() as u32).to_le_bytes());
            bytes.extend((name.len() as u16).to_le_bytes());
            bytes.extend(0u16.to_le_bytes());
            bytes.extend(name.as_bytes());
            bytes.extend(&data);
            listed.extend(ENTRY.to_le_bytes());
            listed.extend(20u16.to_le_bytes());
            listed.extend(20u16.to_le_bytes());
            listed.extend(0u16.to_le_bytes());
            listed.extend(method.to_le_bytes());
            listed.extend([0u8; 8]);
            listed.extend((data.len() as u32).to_le_bytes());
            listed.extend((content.len() as u32).to_le_bytes());
            listed.extend((name.len() as u16).to_le_bytes());
            listed.extend([0u8; 12]);
            listed.extend(local_at.to_le_bytes());
            listed.extend(name.as_bytes());
        }
        let offset = bytes.len() as u32;
        bytes.extend(&listed);
        bytes.extend(0x0605_4b50u32.to_le_bytes());
        bytes.extend([0u8; 4]);
        bytes.extend((entries.len() as u16).to_le_bytes());
        bytes.extend((entries.len() as u16).to_le_bytes());
        bytes.extend((listed.len() as u32).to_le_bytes());
        bytes.extend(offset.to_le_bytes());
        bytes.extend(0u16.to_le_bytes());
        bytes
    }

    /// A program `rimstack.exe` and the data folder's `update` folder holding a build of
    /// `content`, with what its `build.txt` says changed by `said`.
    fn left(
        old: &[u8],
        content: &[u8],
        deflated: bool,
        said: impl FnOnce(&mut Build),
    ) -> (tempfile::TempDir, PathBuf, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let programs = tmp.path().join("Programs/RimStack");
        std::fs::create_dir_all(&programs).unwrap();
        let program = programs.join("rimstack.exe");
        std::fs::write(&program, old).unwrap();
        let update = folder(&tmp.path().join("RimStack"));
        std::fs::create_dir_all(&update).unwrap();
        let zip = zip_of(&[("rimstack.exe", content)], deflated);
        std::fs::write(update.join(PROGRAM), zip).unwrap();
        let mut build = Build {
            commit: "3e78217".into(),
            sha256: sha256_hex(content),
            size: content.len() as u64,
        };
        said(&mut build);
        let text = format!(
            "commit={}\r\nsha256={}\r\nsize={}\r\n",
            build.commit, build.sha256, build.size
        );
        std::fs::write(update.join(BUILD), text).unwrap();
        (tmp, program, update)
    }

    fn new_build() -> Vec<u8> {
        // Long and partly alike, as a program is, so that deflating it does something.
        let mut bytes = Vec::new();
        for n in 0u32..200_000 {
            bytes.extend((n % 251).to_le_bytes());
            bytes.extend(b"RimStack");
        }
        bytes
    }

    #[test]
    fn a_build_left_takes_the_programs_place_and_the_one_it_replaced_is_kept() {
        for deflated in [true, false] {
            let content = new_build();
            let (_tmp, program, update) = left(b"old build", &content, deflated, |_| {});
            let taken = take(&update, &program, "04cc1d7").unwrap();
            let Taken::Installed(build) = taken else {
                panic!("{taken:?}")
            };
            assert_eq!(build.commit, "3e78217");
            assert_eq!(std::fs::read(&program).unwrap(), content);
            let previous = program.with_file_name("rimstack-previous.exe");
            assert_eq!(std::fs::read(previous).unwrap(), b"old build");
            assert!(!program.with_file_name("rimstack-new.exe").exists());
            assert!(!update.join(BUILD).exists() && !update.join(PROGRAM).exists());
            assert_eq!(take(&update, &program, "3e78217").unwrap(), Taken::Nothing);
        }
    }

    #[test]
    fn the_build_already_running_is_taken_away_and_nothing_is_replaced() {
        let (_tmp, program, update) = left(b"old build", b"same build", false, |_| {});
        assert_eq!(take(&update, &program, "3e78217").unwrap(), Taken::Running);
        assert_eq!(
            take(&update, &program, "3e78217abcdef").unwrap(),
            Taken::Nothing
        );
        assert_eq!(std::fs::read(&program).unwrap(), b"old build");
        assert!(!update.join(BUILD).exists() && !update.join(PROGRAM).exists());
    }

    #[test]
    fn a_build_that_is_not_what_its_build_txt_says_is_never_put_in_place() {
        let wrongs: [(&str, Box<dyn Fn(&mut Build)>); 2] = [
            (
                "sha256",
                Box::new(|b: &mut Build| b.sha256 = "0".repeat(64)),
            ),
            ("size", Box::new(|b: &mut Build| b.size += 1)),
        ];
        for (what, said) in wrongs {
            let (_tmp, program, update) = left(b"old build", &new_build(), true, said);
            let problem = take(&update, &program, "04cc1d7").unwrap_err();
            assert_eq!(problem.kind(), Kind::Format, "{what}: {problem}");
            assert_eq!(std::fs::read(&program).unwrap(), b"old build", "{what}");
            assert!(!program.with_file_name("rimstack-previous.exe").exists());
            assert!(!program.with_file_name("rimstack-new.exe").exists());
            assert!(
                !update.join(PROGRAM).exists(),
                "{what}: a wrong build is let go of"
            );
        }
    }

    #[test]
    fn a_zip_of_another_program_or_of_more_than_one_file_is_refused() {
        let (_tmp, program, update) = left(b"old build", b"new", false, |_| {});
        let two = zip_of(&[("rimstack.exe", b"new"), ("other.dll", b"x")], false);
        std::fs::write(update.join(PROGRAM), two).unwrap();
        assert!(take(&update, &program, "04cc1d7").is_err());
        let (_tmp, program, update) = left(b"old build", b"new", false, |_| {});
        let other = zip_of(&[("steamcmd.exe", b"new")], false);
        std::fs::write(update.join(PROGRAM), other).unwrap();
        assert!(take(&update, &program, "04cc1d7").is_err());
        assert_eq!(std::fs::read(&program).unwrap(), b"old build");
        let (_tmp, program, update) = left(b"old build", b"new", false, |_| {});
        std::fs::write(update.join(PROGRAM), b"PK not a zip").unwrap();
        assert!(take(&update, &program, "04cc1d7").is_err());
        assert_eq!(std::fs::read(&program).unwrap(), b"old build");
    }

    #[test]
    fn a_build_txt_missing_a_line_is_no_build() {
        let (_tmp, program, update) = left(b"old build", b"new", false, |_| {});
        std::fs::write(update.join(BUILD), "commit=3e78217\nsize=3\n").unwrap();
        assert_eq!(take(&update, &program, "04cc1d7").unwrap(), Taken::Nothing);
        std::fs::write(update.join(BUILD), "commit=not hex\nsha256=x\nsize=3\n").unwrap();
        assert_eq!(read(&update), None);
    }

    #[test]
    fn settings_left_are_read_once() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(
            tmp.path().join(SETTINGS),
            "autoUpdates=on\r\n\r\n packApplies = off\r\nno line\r\n",
        )
        .unwrap();
        let read = take_settings(tmp.path());
        let pair = |n: &str, v: &str| (n.to_string(), v.to_string());
        assert_eq!(
            read,
            [pair("autoUpdates", "on"), pair("packApplies", "off")]
        );
        assert!(take_settings(tmp.path()).is_empty());
    }

    /// The program that runs is renamed under it, as Windows allows, and the new build goes
    /// where it was. Tried with a copy of Windows' own ping, kept running meanwhile.
    #[cfg(windows)]
    #[test]
    fn a_running_program_is_replaced_by_a_build_left_for_it() {
        let content = new_build();
        let (_tmp, program, update) = left(b"", &content, true, |_| {});
        let ping = Path::new(&std::env::var("SystemRoot").unwrap()).join("System32/PING.EXE");
        std::fs::copy(ping, &program).unwrap();
        let mut running = std::process::Command::new(&program)
            .args(["-n", "8", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(500));
        assert!(
            std::fs::write(&program, b"over it").is_err(),
            "a running program cannot be written over"
        );
        let taken = take(&update, &program, "04cc1d7");
        let still = running.try_wait().unwrap().is_none();
        let _ = running.kill();
        let _ = running.wait();
        assert!(matches!(taken, Ok(Taken::Installed(_))), "{taken:?}");
        assert!(still, "the program ran while it was replaced");
        assert_eq!(std::fs::read(&program).unwrap(), content);
        assert!(program.with_file_name("rimstack-previous.exe").is_file());
    }
}
