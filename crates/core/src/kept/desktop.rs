//! A Linux desktop reads a window's icon and name from an installed entry, not from
//! the program itself, so the program writes that entry and its icon.

use std::path::Path;

pub fn program_to_list(
    exe: &Path,
    var: impl Fn(&str) -> Option<std::ffi::OsString>,
) -> Option<std::path::PathBuf> {
    if var("FLATPAK_ID").is_some() || var("SNAP").is_some() {
        return None;
    }
    match var("APPIMAGE") {
        Some(image) => Some(image.into()),
        None => Some(exe.to_path_buf()),
    }
}

/// The words of an `Exec` line, quotes kept: a quoted word may hold spaces.
fn words(exec: &str) -> impl Iterator<Item = &str> {
    let mut quoted = false;
    exec.split(move |c: char| {
        quoted ^= c == '"';
        c.is_whitespace() && !quoted
    })
    .filter(|word| !word.is_empty())
}

fn starts(exec: &str, exe: &Path) -> bool {
    let file = dunce::canonicalize(exe).ok();
    words(exec).any(|word| {
        let word = word.replace('"', "");
        Path::new(&word) == exe || file.is_some() && dunce::canonicalize(&word).ok() == file
    })
}

/// The `env NAME=value …` an `Exec` line begins with, empty without one.
fn environment(exec: &str) -> String {
    let mut words = words(exec);
    let Some(env) = words
        .next()
        .filter(|word| word.rsplit('/').next() == Some("env"))
    else {
        return String::new();
    };
    let set: Vec<&str> = words.take_while(|word| word.contains('=')).collect();
    match set.is_empty() {
        true => String::new(),
        false => format!("{env} {} ", set.join(" ")),
    }
}

/// An entry that starts `exe` is the user's to edit and is left alone; one that starts
/// another path is written again, with the environment it set. The result says whether the
/// desktop must be told its icons changed.
pub fn install(data_home: &Path, exe: &Path, entry: &str, icon: &[u8]) -> std::io::Result<bool> {
    let listed_at = data_home.join("applications/rimstack.desktop");
    let listed = std::fs::read_to_string(&listed_at).unwrap_or_default();
    let exec = listed
        .lines()
        .find_map(|line| line.strip_prefix("Exec="))
        .unwrap_or_default();
    let wanted = match starts(exec, exe) {
        true => listed.clone(),
        false => {
            let launch = format!("Exec={}\"{}\"", environment(exec), exe.display());
            let entry: Vec<&str> = entry
                .lines()
                .map(|line| match line.starts_with("Exec=") {
                    true => launch.as_str(),
                    false => line,
                })
                .collect();
            entry.join("\n") + "\n"
        }
    };
    let files = [
        (listed_at, wanted.into_bytes()),
        (
            data_home.join("icons/hicolor/scalable/apps/rimstack.svg"),
            icon.to_vec(),
        ),
    ];
    let mut wrote = false;
    for (path, wanted) in files {
        if std::fs::read(&path).is_ok_and(|now| now == wanted) {
            continue;
        }
        wrote = true;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&path, wanted)?;
    }
    // A desktop re-reads a theme only when its folder is newer than its icon list, so the
    // folder is marked changed.
    let theme = data_home.join("icons/hicolor");
    let written = |path: &Path| std::fs::metadata(path).and_then(|m| m.modified());
    let icon = theme.join("scalable/apps/rimstack.svg");
    let stale = wrote || written(&icon)? > written(&theme)?;
    if stale {
        std::fs::File::open(&theme)?.set_modified(std::time::SystemTime::now())?;
    }
    Ok(stale)
}

#[cfg(test)]
mod tests {
    use super::*;

    // `install` marks the theme's folder changed by opening it, which Windows refuses for a folder.
    #[cfg(unix)]
    #[test]
    fn the_entry_points_at_the_program_and_is_written_once() {
        let home = tempfile::tempdir().unwrap();
        let entry = "[Desktop Entry]\nName=RimStack\nExec=rimstack\nIcon=rimstack";
        install(
            home.path(),
            Path::new("/opt/Rim Stack/rimstack"),
            entry,
            b"<svg/>",
        )
        .unwrap();
        let written = home.path().join("applications/rimstack.desktop");
        assert_eq!(
            std::fs::read_to_string(&written).unwrap(),
            "[Desktop Entry]\nName=RimStack\nExec=\"/opt/Rim Stack/rimstack\"\nIcon=rimstack\n"
        );
        let icon = home.path().join("icons/hicolor/scalable/apps/rimstack.svg");
        assert_eq!(std::fs::read(&icon).unwrap(), b"<svg/>");
        let before = std::fs::metadata(&written).unwrap().modified().unwrap();
        let again = install(
            home.path(),
            Path::new("/opt/Rim Stack/rimstack"),
            entry,
            b"<svg/>",
        );
        assert!(!again.unwrap());
        assert_eq!(
            std::fs::metadata(&written).unwrap().modified().unwrap(),
            before
        );
        install(
            home.path(),
            Path::new("/usr/bin/rimstack"),
            entry,
            b"<svg/>",
        )
        .unwrap();
        assert!(
            std::fs::read_to_string(&written)
                .unwrap()
                .contains("Exec=\"/usr/bin/rimstack\"")
        );
    }

    #[cfg(unix)]
    const ENTRY: &str = "[Desktop Entry]\nName=RimStack\nExec=rimstack\n";

    /// What the entry holds after `exe` is started with `listed` there.
    #[cfg(unix)]
    fn entry_after(listed: &str, exe: &Path) -> String {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("applications/rimstack.desktop");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, listed).unwrap();
        install(home.path(), exe, ENTRY, b"<svg/>").unwrap();
        std::fs::read_to_string(&path).unwrap()
    }

    #[cfg(unix)]
    #[test]
    fn an_entry_that_starts_the_program_is_the_user_s() {
        for (exec, exe) in [
            (
                "env RIMSTACK_GAME=/games/rw /home/a/RimStack-1.2.0.AppImage",
                "/home/a/RimStack-1.2.0.AppImage",
            ),
            (
                r#"env "A=b c" "/opt/Rim Stack/rimstack" --find=x"#,
                "/opt/Rim Stack/rimstack",
            ),
        ] {
            let listed = format!("[Desktop Entry]\nName=Mine\nExec={exec}");
            assert_eq!(entry_after(&listed, Path::new(exe)), listed);
        }
    }

    #[cfg(unix)]
    #[test]
    fn an_entry_that_starts_the_program_through_a_link_is_the_user_s() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("RimStack-1.2.0.AppImage");
        let link = dir.path().join("RimStack.AppImage");
        std::fs::write(&exe, "").unwrap();
        std::os::unix::fs::symlink(&exe, &link).unwrap();
        let listed = format!("[Desktop Entry]\nExec=env A=b {}\n", link.display());
        assert_eq!(entry_after(&listed, &exe), listed);
    }

    #[cfg(unix)]
    #[test]
    fn an_entry_for_another_path_is_written_again_with_its_environment() {
        let exe = Path::new("/home/a/RimStack");
        for (listed, exec) in [
            (
                r#"Exec=env RIMSTACK_GAME=/games/rw "A=b c" /home/a/RimStack-1.2.0 --find=x"#,
                r#"env RIMSTACK_GAME=/games/rw "A=b c" "/home/a/RimStack""#,
            ),
            (
                "Exec=/usr/bin/env A=b /x",
                r#"/usr/bin/env A=b "/home/a/RimStack""#,
            ),
            ("Exec=env /x", r#""/home/a/RimStack""#),
            (r#"Exec="/home/a/RimStack-old""#, r#""/home/a/RimStack""#),
            ("Name=No command", r#""/home/a/RimStack""#),
        ] {
            assert_eq!(
                entry_after(&format!("[Desktop Entry]\n{listed}\n"), exe),
                format!("[Desktop Entry]\nName=RimStack\nExec={exec}\n")
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn an_icon_newer_than_its_theme_s_folder_marks_the_folder_changed() {
        let home = tempfile::tempdir().unwrap();
        let exe = Path::new("/usr/bin/rimstack");
        assert!(install(home.path(), exe, "Exec=rimstack", b"<svg/>").unwrap());
        assert!(!install(home.path(), exe, "Exec=rimstack", b"<svg/>").unwrap());
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert!(install(home.path(), exe, "Exec=rimstack", b"<svg>new</svg>").unwrap());
        let theme = home.path().join("icons/hicolor");
        let icon = theme.join("scalable/apps/rimstack.svg");
        let at = |path: &Path| std::fs::metadata(path).unwrap().modified().unwrap();
        assert!(at(&theme) >= at(&icon));
    }

    #[test]
    fn a_package_s_own_entry_is_left_alone_and_an_appimage_is_listed_by_its_file() {
        let exe = Path::new("/tmp/.mount_RimStaXyz/usr/bin/rimstack");
        let set = |name: &'static str, value: &'static str| {
            move |asked: &str| (asked == name).then(|| value.into())
        };
        assert_eq!(program_to_list(exe, |_| None), Some(exe.to_path_buf()));
        assert_eq!(
            program_to_list(exe, set("FLATPAK_ID", "io.github.RimStack")),
            None
        );
        assert_eq!(program_to_list(exe, set("SNAP", "/snap/rimstack/1")), None);
        assert_eq!(
            program_to_list(exe, set("APPIMAGE", "/home/a/RimStack.AppImage")),
            Some("/home/a/RimStack.AppImage".into())
        );
    }
}
