use crate::base::error::Error;
use crate::mods::library::{Installed, Library};
use crate::rimworld::paths::Source;
use crate::rimworld::workshop::Details;
use crate::said;
use crate::sources::downloads;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

const LARGEST: u64 = 4 << 20;

pub const CACHE_CAP: u64 = 200 << 20;

/// `https` only, on Steam's image hosts, with no login, port or odd characters in the host.
pub fn is_steam_image(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    if rest.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let plain = !host.is_empty()
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.');
    let shared = host.starts_with("shared.")
        && host.ends_with(".steamstatic.com")
        && host.len() > "shared..steamstatic.com".len();
    plain
        && (host == "images.steamusercontent.com"
            || host == "steamuserimages-a.akamaihd.net"
            || shared)
}

const LARGEST_IN_TEXT: u64 = 8 << 20;

/// `https` on any named host: no login, port, address in numbers or odd characters.
pub fn is_https_image(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    if rest.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let named = host.contains('.')
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
        && host.chars().any(|c| c.is_ascii_alphabetic())
        && !host.ends_with(".local")
        && !host.ends_with(".internal");
    named && !host.starts_with(['.', '-']) && !host.ends_with(['.', '-'])
}

pub fn file_name(url: &str) -> String {
    let hash = url.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{hash:016x}.img")
}

/// An existing file is returned as it is. Blocks on the network otherwise.
pub fn fetch(url: &str, folder: &Path) -> Result<PathBuf, Error> {
    if !is_steam_image(url) {
        return Err(Error::refused(said!("previews are only loaded from Steam")));
    }
    get(url, folder, LARGEST)
}

pub fn fetch_in_text(url: &str, folder: &Path) -> Result<PathBuf, Error> {
    if !is_https_image(url) {
        return Err(Error::refused(said!("images require HTTPS")));
    }
    get(url, folder, LARGEST_IN_TEXT)
}

fn get(url: &str, folder: &Path, largest: u64) -> Result<PathBuf, Error> {
    let path = folder.join(file_name(url));
    if path.is_file() {
        if let Ok(file) = std::fs::File::options().write(true).open(&path) {
            let _ = file.set_modified(std::time::SystemTime::now());
        }
        return Ok(path);
    }
    download(url, &path, largest)?;
    Ok(path)
}

fn download(url: &str, path: &Path, largest: u64) -> Result<(), Error> {
    let failed = crate::base::web::steam_failed;
    static AGENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    let mut response = AGENT
        .get_or_init(|| crate::base::web::agent(crate::base::web::ANSWER))
        .get(url)
        .call()
        .map_err(crate::base::web::failed)?;
    let bytes = crate::base::web::read_bytes(&mut response, largest).map_err(failed)?;
    crate::base::atomic_file::write(path, bytes)
}

/// For the fixture, which never reaches the network: a plain 16 by 9 picture in the colour the
/// address gives, written as a binary PPM.
pub fn made_up(url: &str, folder: &Path) -> Result<PathBuf, Error> {
    if !is_steam_image(url) {
        return Err(Error::refused(said!("previews are only loaded from Steam")));
    }
    painted(url, folder)
}

pub fn made_up_in_text(url: &str, folder: &Path) -> Result<PathBuf, Error> {
    if !is_https_image(url) {
        return Err(Error::refused(said!("images require HTTPS")));
    }
    painted(url, folder)
}

fn painted(url: &str, folder: &Path) -> Result<PathBuf, Error> {
    let path = folder.join(file_name(url));
    if !path.is_file() {
        paint(url, &path)?;
    }
    Ok(path)
}

fn paint(url: &str, path: &Path) -> Result<(), Error> {
    let hash = file_name(url).into_bytes();
    let colour = [hash[0], hash[1], hash[2]].map(|b| 80 + b % 120);
    let mut bytes = b"P6\n16 9\n255\n".to_vec();
    for _ in 0..16 * 9 {
        bytes.extend(colour);
    }
    crate::base::atomic_file::write(path, bytes)
}

pub fn trim(folder: &Path, cap: u64) {
    let mut files: Vec<(std::time::SystemTime, u64, PathBuf)> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let meta = entry.metadata().ok().filter(|m| m.is_file())?;
            Some((meta.modified().ok()?, meta.len(), entry.path()))
        })
        .collect();
    let mut total: u64 = files.iter().map(|(_, size, _)| size).sum();
    files.sort();
    for (_, size, path) in files {
        if total <= cap {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total -= size;
        }
    }
}

/// Where Steam's picture of a Workshop mod with none of its own is kept, by its Workshop id.
pub fn of_workshop(folder: &Path, id: &str) -> PathBuf {
    folder.join(format!("{id}.img"))
}

/// The Workshop mods, and copies of them, whose folder holds no picture.
fn pictureless<'a>(library: &'a Library, folder: &Path) -> HashSet<&'a str> {
    let from_steam = |m: &&Installed| m.source == Source::Workshop || downloads::is_copy(m);
    let own = |m: &&Installed| m.preview.as_ref().is_some_and(|p| !p.starts_with(folder));
    let mods = library.installed.iter().filter(from_steam);
    mods.filter(|m| !own(m))
        .map(|m| m.folder.as_str())
        .collect()
}

/// Each mod without a picture of its own is shown with the one `keep` fetched for it.
pub fn lend(library: &mut Library, folder: &Path) {
    let lent: HashSet<String> = pictureless(library, folder)
        .into_iter()
        .map(str::to_string)
        .collect();
    for m in &mut library.installed {
        let kept = of_workshop(folder, &m.folder);
        if lent.contains(&m.folder) && kept.is_file() {
            m.preview = Some(kept);
        }
    }
}

/// Asked for the ids Steam answered without a picture: the address of another one of each,
/// `None` for a mod with none at all.
pub type Elsewhere<'a> = dyn Fn(&[String]) -> Vec<(String, Result<Option<String>, Error>)> + 'a;

/// Fetches Steam's picture of each mod without one of its own that `answered` names, unless
/// `kept` (Workshop id to the picture's address, empty for a mod with none anywhere) holds it
/// already, and lets go of those no longer wanted. True when a picture came or went.
pub fn keep(
    library: &Library,
    answered: &[Details],
    kept: &mut BTreeMap<String, String>,
    folder: &Path,
    fetch: &(dyn Fn(&str, &Path) -> Result<(), Error> + Sync),
    elsewhere: &Elsewhere,
) -> bool {
    let wanted = pictureless(library, folder);
    let gone: Vec<String> = kept
        .keys()
        .filter(|id| !wanted.contains(id.as_str()))
        .cloned()
        .collect();
    for id in &gone {
        kept.remove(id);
        let _ = std::fs::remove_file(of_workshop(folder, id));
    }
    let held = |id: &str, url: &str| {
        let there = || of_workshop(folder, id).is_file();
        kept.get(id)
            .is_some_and(|k| k == url && (url.is_empty() || there()))
    };
    let mut asked = Vec::new();
    let mut bare = Vec::new();
    for d in answered.iter().filter(|d| wanted.contains(d.id.as_str())) {
        match d.picture() {
            "" if kept.contains_key(&d.id) => {}
            "" => bare.push(d.id.clone()),
            url if held(&d.id, url) => {}
            url => asked.push((d.id.clone(), url.to_string())),
        }
    }
    for (id, found) in elsewhere(&bare) {
        match found {
            Ok(Some(url)) => asked.push((id, url)),
            Ok(None) => drop(kept.insert(id, String::new())),
            Err(problem) => crate::problem!("{problem}"),
        }
    }
    use rayon::prelude::*;
    let fetched: Vec<(String, String)> = asked
        .into_par_iter()
        .filter(|(id, url)| match fetch(url, &of_workshop(folder, id)) {
            Ok(()) => true,
            Err(problem) => {
                crate::problem!("{problem}");
                false
            }
        })
        .collect();
    let came = !fetched.is_empty();
    kept.extend(fetched);
    came || !gone.is_empty()
}

/// The first of the extra pictures a Workshop page shows, as Steam keeps it. Only the id is
/// sent. Blocks on the network.
pub fn on_workshop_page(id: &str) -> Result<Option<String>, Error> {
    let page = format!("https://steamcommunity.com/sharedfiles/filedetails/?id={id}");
    let mut answer = crate::base::web::community_agent()
        .get(&page)
        .call()
        .map_err(crate::base::web::failed)?;
    let status = answer.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(crate::base::web::steam_failed(status));
    }
    let text = crate::base::web::read_text(&mut answer, crate::base::web::MOST_STEAM_ANSWER)
        .map_err(crate::base::web::failed)?;
    Ok(first_screenshot(&text))
}

/// The page lists them as `rgFullScreenshotURLs = [ { 'previewid' : '…', 'url': '…' }, … ];`,
/// each address asking for a size after its `?`.
fn first_screenshot(page: &str) -> Option<String> {
    let list = page.split_once("rgFullScreenshotURLs = [")?.1;
    let list = &list[..list.find("];")?];
    let url = list.split_once("'url': '")?.1.split(['\'', '?']).next()?;
    is_steam_image(url).then(|| url.to_string())
}

/// Downloads anew, from Steam only.
pub fn fetch_to(url: &str, to: &Path) -> Result<(), Error> {
    if !is_steam_image(url) {
        return Err(Error::refused(said!("previews are only loaded from Steam")));
    }
    download(url, to, LARGEST)
}

pub fn made_up_to(url: &str, to: &Path) -> Result<(), Error> {
    if !is_steam_image(url) {
        return Err(Error::refused(said!("previews are only loaded from Steam")));
    }
    paint(url, to)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn a_picture_of_a_description_may_be_on_any_named_https_host() {
        assert!(is_https_image("https://i.imgur.com/a.png"));
        assert!(is_https_image(
            "https://images.steamusercontent.com/ugc/1/2/"
        ));
        for no in [
            "http://i.imgur.com/a.png",
            "https://127.0.0.1/a.png",
            "https://localhost/a.png",
            "https://[::1]/a.png",
            "https://user@i.imgur.com/a.png",
            "https://i.imgur.com:8080/a.png",
            "https://printer.local/a.png",
            "https://a b.example/a.png",
        ] {
            assert!(!is_https_image(no), "{no}");
        }
    }

    #[test]
    fn only_https_urls_on_steams_image_hosts_are_taken() {
        let yes = [
            "https://images.steamusercontent.com/ugc/123/ABCDEF/",
            "https://images.steamusercontent.com/ugc/1/2/?imw=268&ima=fit",
            "https://steamuserimages-a.akamaihd.net/ugc/1/2/",
            "https://shared.fastly.steamstatic.com/store_item_assets/a.jpg",
        ];
        let no = [
            "http://images.steamusercontent.com/ugc/1/2/",
            "https://images.steamusercontent.com.evil.example/ugc/1/",
            "https://evil.example/images.steamusercontent.com/",
            "https://images.steamusercontent.com@evil.example/",
            "https://images.steamusercontent.com:8080/",
            "https://shared.steamstatic.com/",
            "https://other.steamstatic.com/a.jpg",
            "file:///etc/passwd",
            "https://",
            "",
        ];
        assert!(yes.iter().all(|url| is_steam_image(url)));
        assert!(no.iter().all(|url| !is_steam_image(url)));
    }

    #[test]
    fn a_workshop_mod_without_a_picture_is_shown_with_steam_s_until_it_has_its_own() {
        use crate::mods::library::{build, scan};
        use crate::rimworld::paths::ModRoot;
        let tmp = tempfile::tempdir().unwrap();
        let (workshop, folder) = (tmp.path().join("294100"), tmp.path().join("pictures"));
        std::fs::create_dir_all(&folder).unwrap();
        let picture = |id: &str| workshop.join(id).join("About/Preview.png");
        for id in ["1", "2", "3", "4"] {
            let about = workshop.join(id).join("About");
            std::fs::create_dir_all(&about).unwrap();
            let xml = format!("<ModMetaData><packageId>a.m{id}</packageId></ModMetaData>");
            std::fs::write(about.join("About.xml"), xml).unwrap();
        }
        std::fs::write(picture("2"), "").unwrap();
        let read = || {
            let root = ModRoot {
                path: workshop.clone(),
                source: Source::Workshop,
            };
            let mut library = build(scan(&[root]), &[], "1.6");
            lend(&mut library, &folder);
            library
        };
        let shown = |library: &Library, id: &str| {
            let m = library.installed.iter().find(|m| m.folder == id);
            m.and_then(|m| m.preview.clone())
        };
        let url = |id: &str| format!("https://images.steamusercontent.com/ugc/{id}/");
        let answered = ["1", "2", "3", "4"].map(|id| Details {
            id: id.to_string(),
            screenshots: (id != "3" && id != "4")
                .then(|| url(id))
                .into_iter()
                .collect(),
            ..Details::default()
        });
        let (fetched, asked) = (Mutex::new(Vec::new()), Mutex::new(Vec::new()));
        let fetch = |url: &str, to: &Path| {
            fetched.lock().unwrap().push(url.to_string());
            made_up_to(url, to)
        };
        let elsewhere = |ids: &[String]| {
            asked.lock().unwrap().extend_from_slice(ids);
            let found = |id: &String| (id == "3").then(|| url(id));
            ids.iter().map(|id| (id.clone(), Ok(found(id)))).collect()
        };
        let mut kept = BTreeMap::new();
        let mut keep =
            |library: &Library| keep(library, &answered, &mut kept, &folder, &fetch, &elsewhere);

        assert!(keep(&read()));
        assert!(!keep(&read()));
        fetched.lock().unwrap().sort();
        assert_eq!(*fetched.lock().unwrap(), [url("1"), url("3")]);
        assert_eq!(*asked.lock().unwrap(), ["3", "4"]);
        let library = read();
        assert_eq!(shown(&library, "1"), Some(of_workshop(&folder, "1")));
        assert_eq!(shown(&library, "2"), Some(picture("2")));
        assert_eq!(shown(&library, "3"), Some(of_workshop(&folder, "3")));
        assert_eq!(shown(&library, "4"), None);

        std::fs::write(picture("1"), "").unwrap();
        assert!(keep(&read()));
        assert!(!of_workshop(&folder, "1").exists());
        assert_eq!(shown(&read(), "1"), Some(picture("1")));
    }

    #[test]
    fn the_first_full_size_screenshot_is_read_from_a_workshop_page() {
        let page = "var rgScreenshotURLs = {\n'7': 'https://images.steamusercontent.com/ugc/1/A/?imw=637'\n};\n\
            var rgFullScreenshotURLs = [\n{ 'previewid' : '7', 'url': 'https://images.steamusercontent.com/ugc/1/A/?imw=5000&imh=5000' },\n\
            { 'previewid' : '8', 'url': 'https://images.steamusercontent.com/ugc/2/B/?imw=5000' },\n];";
        assert_eq!(
            first_screenshot(page).as_deref(),
            Some("https://images.steamusercontent.com/ugc/1/A/")
        );
        assert_eq!(first_screenshot("var rgFullScreenshotURLs = [\n];"), None);
        assert_eq!(first_screenshot("<html></html>"), None);
    }

    #[test]
    fn a_name_is_stable_safe_and_different_per_url() {
        let a = file_name("https://images.steamusercontent.com/ugc/1/2/");
        assert_eq!(a, file_name("https://images.steamusercontent.com/ugc/1/2/"));
        assert_ne!(a, file_name("https://images.steamusercontent.com/ugc/1/3/"));
        assert!(a.chars().all(|c| c.is_ascii_alphanumeric() || c == '.'));
    }

    #[test]
    fn a_folder_over_its_cap_loses_the_files_least_recently_used_first() {
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str, age: u64| {
            let path = dir.path().join(name);
            std::fs::write(&path, [0u8; 10]).unwrap();
            let when = std::time::SystemTime::now() - std::time::Duration::from_secs(age);
            let file = std::fs::File::options().write(true).open(&path).unwrap();
            file.set_modified(when).unwrap();
        };
        at("old", 300);
        at("middle", 200);
        at("new", 100);
        trim(dir.path(), 30);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 3);
        trim(dir.path(), 15);
        let left: Vec<String> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(left, ["new"]);
    }

    #[test]
    fn a_file_reused_is_the_most_recently_used() {
        let dir = tempfile::tempdir().unwrap();
        let url = "https://images.steamusercontent.com/ugc/1/2/";
        let path = dir.path().join(file_name(url));
        std::fs::write(&path, b"x").unwrap();
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        let file = std::fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(old).unwrap();
        fetch(url, dir.path()).unwrap();
        assert!(std::fs::metadata(&path).unwrap().modified().unwrap() > old);
    }

    #[test]
    fn a_file_already_there_is_returned_and_a_foreign_url_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let url = "https://images.steamusercontent.com/ugc/1/2/";
        let path = dir.path().join(file_name(url));
        std::fs::write(&path, b"x").unwrap();
        assert_eq!(fetch(url, dir.path()).unwrap(), path);
        assert!(fetch("https://evil.example/a.png", dir.path()).is_err());
    }
}
