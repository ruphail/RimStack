use crate::base::error::{Error, Result};
use crate::said;

use std::path::Path;

pub fn page(mod_root: &Path) -> Option<String> {
    let config = std::fs::read_to_string(mod_root.join(".git").join("config")).ok()?;
    let mut in_origin = false;
    for line in config.lines().map(str::trim) {
        if line.starts_with('[') {
            in_origin = line == "[remote \"origin\"]";
        } else if let Some(("url", url)) = line.split_once('=').map(|(k, v)| (k.trim(), v.trim()))
            && in_origin
        {
            return web(url);
        }
    }
    None
}

fn web(remote: &str) -> Option<String> {
    let remote = remote.strip_suffix(".git").unwrap_or(remote);
    if remote.starts_with("https://") || remote.starts_with("http://") {
        return Some(remote.to_string());
    }
    let (host, path) = remote.strip_prefix("git@")?.split_once(':')?;
    Some(format!("https://{host}/{path}"))
}

/// An https link's first two path parts make the repository, whatever follows them.
/// Steam's own pages are never repositories.
pub fn links_in(text: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for word in text.split(|c: char| c.is_whitespace() || c == ',' || c == '<' || c == '>') {
        let Some(rest) = word.strip_prefix("https://") else {
            continue;
        };
        let mut parts = rest.split(['/', '?', '#']).filter(|part| !part.is_empty());
        let (Some(host), Some(owner), Some(repo)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        if host.contains("steam") || !host.contains('.') {
            continue;
        }
        let repo = repo.strip_suffix(".git").unwrap_or(repo);
        let link = format!("https://{host}/{owner}/{repo}");
        if !repo.is_empty() && !found.contains(&link) {
            found.push(link);
        }
    }
    found
}

/// A mod's `.git` may be a stranger's: these settings stop Git running programs it names.
/// Submodules' settings are not read; `in_checkout` refuses the rest.
fn git() -> std::process::Command {
    let nowhere = if cfg!(windows) { "NUL" } else { "/dev/null" };
    let mut git = crate::base::program::command("git");
    git.args(["-c", "core.fsmonitor=false"])
        .args(["-c", &format!("core.hooksPath={nowhere}")])
        .args(["-c", "core.sshCommand=ssh"])
        .args(["-c", "protocol.ext.allow=never"])
        .args(["-c", "log.showSignature=false"])
        .args(["-c", "submodule.recurse=false"])
        .args(["-c", "fetch.recurseSubmodules=false"])
        .env("GIT_TERMINAL_PROMPT", "0");
    git
}

/// Settings a plain clone writes, as `section.key` or `section.*.key`. Any other may name
/// a program, so a checkout holding one is refused.
const PLAIN_CLONE: [&str; 27] = [
    "core.repositoryformatversion",
    "core.filemode",
    "core.bare",
    "core.logallrefupdates",
    "core.ignorecase",
    "core.precomposeunicode",
    "core.symlinks",
    "core.worktree",
    "core.autocrlf",
    "extensions.objectformat",
    "extensions.partialclone",
    "remote.*.url",
    "remote.*.fetch",
    "remote.*.promisor",
    "remote.*.partialclonefilter",
    "branch.*.remote",
    "branch.*.merge",
    "branch.*.rebase",
    "branch.*.vscode-merge-base",
    "submodule.active",
    "submodule.*.url",
    "submodule.*.active",
    "user.name",
    "user.email",
    "gui.wmstate",
    "gui.geometry",
    "lfs.repositoryformatversion",
];

/// Takes a key as `git config --name-only` prints it.
fn beyond_a_clone(key: &str) -> Option<String> {
    let key = key.trim().to_lowercase();
    let (section, rest) = key.split_once('.')?;
    let pattern = match rest.rsplit_once('.') {
        Some((_, name)) => format!("{section}.*.{name}"),
        None => key.clone(),
    };
    (!PLAIN_CLONE.contains(&pattern.as_str())).then_some(key)
}

/// Whatever `.git` is (folder, link or pointer file), the repository it reaches must lie
/// inside the mod: a stranger's could name another repository of the user's.
fn repository_of(mod_root: &Path) -> Result<std::path::PathBuf> {
    let dot_git = mod_root.join(".git");
    if dot_git.symlink_metadata().is_err() {
        return Ok(dot_git);
    }
    let named = match std::fs::read_to_string(&dot_git) {
        Ok(pointer) => match pointer.trim().strip_prefix("gitdir:") {
            Some(dir) => mod_root.join(dir.trim()),
            None => dot_git,
        },
        Err(_) => dot_git,
    };
    match (dunce::canonicalize(&named), dunce::canonicalize(mod_root)) {
        (Ok(repository), Ok(root)) if repository.starts_with(&root) => Ok(repository),
        _ => Err(Error::refused(said!(
            "RimStack skips Git operations because .git points outside the mod folder"
        ))),
    }
}

/// The repository is named, so Git never searches a folder above the mod for one.
fn in_checkout(mod_root: &Path) -> Result<std::process::Command> {
    let repository = repository_of(mod_root)?;
    if repository.join("commondir").exists() {
        return Err(Error::refused(said!(
            "RimStack skips Git operations in linked worktrees"
        )));
    }
    let listed = crate::base::program::run(
        git().arg("--git-dir").arg(&repository).args([
            "config",
            "--local",
            "--no-includes",
            "--name-only",
            "--list",
        ]),
        crate::base::program::LOCAL,
    )
    .map_err(not_run)?;
    if !listed.status.success() {
        return Err(Error::refused(said!(
            "{} is not a Git checkout",
            mod_root.display()
        )));
    }
    let mut named: Vec<String> = String::from_utf8_lossy(&listed.stdout)
        .lines()
        .filter_map(beyond_a_clone)
        .collect();
    named.dedup();
    if !named.is_empty() {
        return Err(Error::refused(said!(
            "RimStack skips Git operations because this clone has custom settings ({})",
            named.join(", ")
        )));
    }
    let mut git = git();
    git.arg("--git-dir")
        .arg(&repository)
        .arg("--work-tree")
        .arg(mod_root);
    Ok(git)
}

fn not_run(e: std::io::Error) -> Error {
    Error::program(said!("git could not be run: {}", e))
}

pub fn folder_for(link: &str, mods: &Path) -> std::path::PathBuf {
    mods.join(link.rsplit('/').next().unwrap_or_default())
}

/// Gives its output, or on failure the last line it wrote to stderr.
fn ran(git: &mut std::process::Command, limit: std::time::Duration) -> Result<String> {
    let ran = crate::base::program::run(git, limit).map_err(not_run)?;
    if ran.status.success() {
        return Ok(String::from_utf8_lossy(&ran.stdout).trim().to_string());
    }
    let said = String::from_utf8_lossy(&ran.stderr);
    match said.lines().last() {
        Some(line) => Err(Error::program(line.trim().to_string())),
        None => Err(Error::program(said!("git failed"))),
    }
}

/// Refuses a folder that is there already. Blocks on the network.
pub fn clone(link: &str, mods: &Path) -> Result<std::path::PathBuf> {
    let into = folder_for(link, mods);
    if into.exists() {
        return Err(Error::refused(said!("{} already exists", into.display())));
    }
    // `--` ends the options: a link starting with `-` must not be read as one.
    let mut cloning = git();
    cloning.args(["clone", "--"]).arg(link).arg(&into);
    ran(&mut cloning, crate::base::program::DOWNLOAD)?;
    Ok(into)
}

/// None where Git cannot be run.
pub fn installed() -> Option<String> {
    let said = ran(git().arg("--version"), crate::base::program::LOCAL).ok()?;
    Some(said.trim_start_matches("git version ").to_string())
}

const DEFAULT_BRANCH: &str = "refs/remotes/origin/HEAD";

fn on_a_branch(mod_root: &Path) -> Result<bool> {
    let branch = ["symbolic-ref", "--quiet", "HEAD"];
    Ok(ran(
        in_checkout(mod_root)?.args(branch),
        crate::base::program::LOCAL,
    )
    .is_ok())
}

fn default_branch_noted(mod_root: &Path) -> Result<bool> {
    let noted = ["rev-parse", "--verify", "--quiet", DEFAULT_BRANCH];
    Ok(ran(
        in_checkout(mod_root)?.args(noted),
        crate::base::program::LOCAL,
    )
    .is_ok())
}

/// What the checkout is compared with: its branch's own upstream, or on no branch the default
/// one of its remote.
fn followed(mod_root: &Path) -> Result<&'static str> {
    if on_a_branch(mod_root)? {
        return Ok("@{upstream}");
    }
    match default_branch_noted(mod_root)? {
        true => Ok(DEFAULT_BRANCH),
        false => Err(Error::refused(said!(
            "No branch is checked out and the remote has no default branch"
        ))),
    }
}

fn fetch(mod_root: &Path) -> Result<()> {
    let network = crate::base::program::NETWORK;
    let fetch = ["fetch", "--quiet", "--no-recurse-submodules"];
    ran(in_checkout(mod_root)?.args(fetch), network)?;
    if !on_a_branch(mod_root)? && !default_branch_noted(mod_root)? {
        let ask = ["remote", "set-head", "origin", "--auto"];
        ran(in_checkout(mod_root)?.args(ask), network)?;
    }
    Ok(())
}

/// Fetches from the remote first: blocks on the network.
pub fn behind(mod_root: &Path) -> Result<usize> {
    fetch(mod_root)?;
    behind_last_fetched(mod_root)
}

pub fn behind_last_fetched(mod_root: &Path) -> Result<usize> {
    let ahead = format!("HEAD..{}", followed(mod_root)?);
    let count = ran(
        in_checkout(mod_root)?.args(["rev-list", "--count", &ahead]),
        crate::base::program::LOCAL,
    )?;
    count
        .parse()
        .map_err(|_| Error::format(said!("git said {}", count)))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    pub hash: String,
    /// Seconds since 1970.
    pub time: u64,
    pub text: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct History {
    /// The hash of the commit the folder is at.
    pub at: String,
    pub commits: Vec<Commit>,
}

pub fn short(hash: &str) -> &str {
    hash.get(..7).unwrap_or(hash)
}

pub fn head(mod_root: &Path) -> Result<String> {
    ran(
        in_checkout(mod_root)?.args(["rev-parse", "--verify", "HEAD"]),
        crate::base::program::LOCAL,
    )
}

/// Newest first, those fetched and not applied yet among them.
pub fn history(mod_root: &Path, most: usize) -> Result<History> {
    let log = |from: &[&str]| {
        let mut git = in_checkout(mod_root)?;
        git.args([
            "log",
            "--topo-order",
            "-n",
            &most.to_string(),
            "--pretty=%H%x09%ct%x09%s",
        ])
        .args(from)
        .arg("--");
        ran(&mut git, crate::base::program::LOCAL)
    };
    let said = followed(mod_root)
        .and_then(|followed| log(&["HEAD", followed]))
        .or_else(|_| log(&["HEAD"]))?;
    let commit = |line: &str| {
        let mut parts = line.splitn(3, '\t');
        Some(Commit {
            hash: parts.next()?.to_string(),
            time: parts.next()?.parse().ok()?,
            text: parts.next()?.to_string(),
        })
    };
    Ok(History {
        at: head(mod_root)?,
        commits: said.lines().filter_map(commit).collect(),
    })
}

/// The branch itself is moved, if there is one, so it can still be updated. Refused over local commits, and by
/// Git where a local change would be lost.
pub fn move_to(mod_root: &Path, hash: &str) -> Result<()> {
    let whole = matches!(hash.len(), 40 | 64) && hash.bytes().all(|b| b.is_ascii_hexdigit());
    if !whole {
        return Err(Error::refused(said!("{} is not a commit", hash)));
    }
    let local = crate::base::program::LOCAL;
    let own = format!("{}..HEAD", followed(mod_root)?);
    let own = ran(
        in_checkout(mod_root)?.args(["rev-list", "--count", &own]),
        local,
    )?;
    if own != "0" {
        return Err(Error::refused(said!(
            "Updating would discard local commits"
        )));
    }
    let reset = ["reset", "--quiet", "--keep", hash];
    ran(in_checkout(mod_root)?.args(reset), local)?;
    Ok(())
}

/// Newest first, at most thirty; `since` is seconds since 1970.
pub fn commits_since(mod_root: &Path, since: u64) -> Result<Vec<(u64, String)>> {
    // Git reads `--since=@0` as now.
    let since = (since > 0).then(|| format!("--since=@{since}"));
    commits_of(mod_root, since)
}

/// Those last fetched and not applied yet: newest first, at most thirty.
pub fn commits_ahead(mod_root: &Path) -> Result<Vec<(u64, String)>> {
    commits_of(mod_root, Some(format!("HEAD..{}", followed(mod_root)?)))
}

fn commits_of(mod_root: &Path, which: Option<String>) -> Result<Vec<(u64, String)>> {
    let mut git = in_checkout(mod_root)?;
    git.args(["log", "-n", "30", "--pretty=%ct%x09%s"])
        .args(which);
    let said = ran(&mut git, crate::base::program::LOCAL)?;
    let commit = |line: &str| {
        let (time, text) = line.split_once('\t')?;
        Some((time.parse().ok()?, text.to_string()))
    };
    Ok(said.lines().filter_map(commit).collect())
}

/// Fast-forwards only: local changes or commits make it fail. Blocks on the network.
pub fn update(mod_root: &Path) -> Result<String> {
    let network = crate::base::program::NETWORK;
    if on_a_branch(mod_root)? {
        let pull = ["pull", "--ff-only", "--quiet", "--no-recurse-submodules"];
        ran(in_checkout(mod_root)?.args(pull), network)?;
    } else {
        fetch(mod_root)?;
        let forward = ["merge", "--ff-only", "--quiet", followed(mod_root)?];
        ran(in_checkout(mod_root)?.args(forward), network)?;
    }
    let head = ["log", "-1", "--format=%h %s"];
    ran(
        in_checkout(mod_root)?.args(head),
        crate::base::program::LOCAL,
    )
}

#[cfg(test)]
mod tests;
