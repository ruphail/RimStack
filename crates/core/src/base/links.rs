use std::path::{Path, PathBuf};

/// The path with each link Windows refuses to pass replaced by the folder it names:
/// a symlink made as a file (`mklink` without `/D`) leads to a folder Explorer opens,
/// yet every path through it is not found (#3). Elsewhere the path comes back as given.
pub fn through(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        out.push(part);
        if out.is_dir() {
            continue;
        }
        let Ok(target) = std::fs::read_link(&out) else {
            continue;
        };
        let target = out
            .parent()
            .map_or(target.clone(), |above| above.join(&target));
        if target.is_dir() {
            out = dunce::simplified(&target).to_path_buf();
        }
    }
    out
}

/// Makes `link` lead to the folder `target`. On Windows it is a junction, which needs neither
/// an administrator nor Developer Mode; elsewhere a symlink.
pub fn make(target: &Path, link: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let (link, target) = (dunce::simplified(link), dunce::simplified(target));
        // cmd reads a % as the start of a variable even inside quotes.
        let named = |path: &Path| !path.to_string_lossy().contains('%');
        if !named(link) || !named(target) {
            return Err(std::io::Error::other("a path with % cannot be linked"));
        }
        let mut command = crate::base::program::command("cmd");
        command.raw_arg(format!(
            "/D /C mklink /J \"{}\" \"{}\"",
            link.display(),
            target.display()
        ));
        let out = crate::base::program::run(&mut command, crate::base::program::LOCAL)?;
        if !out.status.success() || !link.is_dir() {
            let said = format!(
                "{} {}",
                String::from_utf8_lossy(&out.stdout).trim(),
                String::from_utf8_lossy(&out.stderr).trim()
            );
            return Err(std::io::Error::other(format!("mklink /J: {}", said.trim())));
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        std::os::unix::fs::symlink(target, link)
    }
}

/// One place written two ways, as Windows allows: either separator, any case, with or without
/// the `\\?\` it puts before a link's target, and a trailing separator or none. Failing that,
/// the two are the same folder once every link and short name in them is followed.
fn same_place(a: &Path, b: &Path) -> bool {
    #[cfg(windows)]
    let alike = {
        let key = |p: &Path| {
            let text = p.to_string_lossy().replace('/', "\\");
            let text = text.strip_prefix("\\\\?\\").unwrap_or(text.as_str());
            let text = text.strip_prefix("\\??\\").unwrap_or(text);
            text.trim_end_matches('\\').to_lowercase()
        };
        key(a) == key(b)
    };
    #[cfg(not(windows))]
    let alike = a.components().eq(b.components());
    let followed = |p: &Path| std::fs::canonicalize(p).ok();
    alike || followed(a).is_some_and(|a| followed(b).is_some_and(|b| a == b))
}

/// Where `link` is a link (on Windows a junction or a symbolic link), the path written in it;
/// a relative one is taken from the link's own folder. The path may no longer be there.
fn target_of(link: &Path) -> Option<PathBuf> {
    let is_link = std::fs::symlink_metadata(link).is_ok_and(|m| m.file_type().is_symlink());
    let to = std::fs::read_link(link).ok().filter(|_| is_link)?;
    match to.is_relative() {
        true => Some(link.parent()?.join(to)),
        false => Some(to),
    }
}

/// Whether `path` is a link (on Windows a junction or a symbolic link), wherever it leads.
pub fn is_link(path: &Path) -> bool {
    target_of(path).is_some()
}

/// Whether `link` is a link whose target is no longer there.
pub fn leads_nowhere(link: &Path) -> bool {
    target_of(link).is_some_and(|to| std::fs::metadata(&to).is_err())
}

/// Whether `link` is a link whose target is `target`, whether or not the target is still
/// there.
pub fn leads_to(link: &Path, target: &Path) -> bool {
    target_of(link).is_some_and(|to| same_place(&to, target))
}

/// Where `link` is a link to a folder directly inside `folder`, the name of that folder: a
/// copy of the game outside Steam is fed with links into Steam's Workshop folder, each to a
/// folder named by its Workshop id.
pub fn leads_into(link: &Path, folder: &Path) -> Option<String> {
    let to = target_of(link)?;
    let name = to.file_name()?.to_string_lossy().into_owned();
    same_place(to.parent()?, folder).then_some(name)
}

/// Takes away `link` where it is a link to `target`, never what it leads to: whether one was
/// taken away. Anything else of that name is left as it is.
pub fn unmake(link: &Path, target: &Path) -> std::io::Result<bool> {
    if !leads_to(link, target) {
        return Ok(false);
    }
    // Windows keeps a link to a folder as a folder of its own; elsewhere it is a file.
    #[cfg(windows)]
    std::fs::remove_dir(link)?;
    #[cfg(not(windows))]
    std::fs::remove_file(link)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_is_taken_away_only_where_it_leads_where_it_is_said_to() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("content/294100/3100000009");
        std::fs::create_dir_all(target.join("About")).unwrap();
        std::fs::write(target.join("About/About.xml"), "<ModMetaData/>").unwrap();
        let mods = tmp.path().join("Mods");
        std::fs::create_dir_all(&mods).unwrap();
        let link = mods.join("3100000009");
        make(&target, &link).unwrap();
        assert!(leads_to(&link, &target));
        let content = tmp.path().join("content/294100");
        assert_eq!(leads_into(&link, &content).as_deref(), Some("3100000009"));
        assert_eq!(leads_into(&link, &mods), None);
        assert_eq!(leads_into(&target, &content), None, "a folder is no link");
        let elsewhere = tmp.path().join("content/294100/3100000008");
        assert!(!leads_to(&link, &elsewhere));
        assert!(
            !unmake(&link, &elsewhere).unwrap(),
            "a link to another folder stays"
        );
        // A real folder of that name is never taken.
        let own = mods.join("3100000008");
        std::fs::create_dir_all(&own).unwrap();
        assert!(!unmake(&own, &elsewhere).unwrap());
        assert!(own.is_dir());
        assert!(unmake(&link, &target).unwrap());
        assert!(
            std::fs::symlink_metadata(&link).is_err(),
            "the link is gone"
        );
        assert!(
            target.join("About/About.xml").is_file(),
            "what it led to stays"
        );
        // A link whose folder Steam has since taken away still goes.
        make(&target, &link).unwrap();
        std::fs::remove_dir_all(&target).unwrap();
        assert!(unmake(&link, &target).unwrap());
        assert!(std::fs::symlink_metadata(&link).is_err());
        assert!(
            !unmake(&link, &target).unwrap(),
            "nothing left to take away"
        );
    }

    #[test]
    fn a_link_made_leads_to_its_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("content/294100/3100000009");
        std::fs::create_dir_all(target.join("About")).unwrap();
        let link = tmp.path().join("Mods/3100000009");
        std::fs::create_dir_all(tmp.path().join("Mods")).unwrap();
        make(&target, &link).unwrap();
        assert!(link.join("About").is_dir());
        assert!(
            make(&target, &link).is_err(),
            "a link is never made over one"
        );
    }

    #[test]
    fn a_path_without_such_a_link_is_kept() {
        let tmp = tempfile::tempdir().unwrap();
        let folder = tmp.path().join("a/b");
        std::fs::create_dir_all(&folder).unwrap();
        assert_eq!(through(&folder), folder);
        let missing = tmp.path().join("a/none/c");
        assert_eq!(through(&missing), missing);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_that_works_is_kept_as_named() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("real/inner")).unwrap();
        std::os::unix::fs::symlink(tmp.path().join("real"), tmp.path().join("link")).unwrap();
        let named = tmp.path().join("link/inner");
        assert_eq!(through(&named), named);
    }

    #[cfg(windows)]
    #[test]
    fn a_file_symlink_to_a_folder_is_passed() {
        let tmp = tempfile::tempdir().unwrap();
        let real = tmp.path().join("real");
        std::fs::create_dir_all(real.join("inner")).unwrap();
        let link = tmp.path().join("link");
        if std::os::windows::fs::symlink_file(&real, &link).is_err() {
            // Creating a symlink needs Developer Mode or an administrator.
            return;
        }
        assert!(
            !link.join("inner").is_dir(),
            "Windows follows a file symlink to a folder itself, so `through` is not needed"
        );
        let passed = through(&link.join("inner"));
        assert!(passed.is_dir());
        assert_eq!(passed, dunce::simplified(&real.join("inner")));
    }
}
