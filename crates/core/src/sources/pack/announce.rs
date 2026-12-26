//! The pack's announcements on Discord, such as Progression's #pack-updates:
//! `➖ "Work History" has been removed from Core`, the mod's Workshop link, then the author's
//! note ("Safe to remove midsave from my experience.").
//!
//! They are read with a bot of the player's own, in a server of the player's own that follows
//! the pack's announcement channel; Discord copies every post there. A player's own login is
//! never used: that is against Discord's terms.

use crate::base::error::Error;
use crate::rimworld::workshop;
use crate::said;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::sync::LazyLock;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Change {
    #[default]
    Added,
    Removed,
}

/// What the author says about changing this mod in a running save.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MidSave {
    Safe,
    Unsafe,
    #[default]
    NotSaid,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Announcement {
    pub message_id: String,
    /// Which change of its message this is, when one post names several.
    #[serde(default)]
    pub part: u32,
    /// As Discord gives it (ISO 8601).
    pub at: String,
    pub change: Change,
    pub title: String,
    pub workshop_id: Option<String>,
    /// The collection named, such as "Core".
    pub collection: String,
    /// The author's words under the link, as written.
    pub note: String,
    pub mid_save: MidSave,
}

/// Snowflakes in time order: a longer number is a later one.
pub fn older(a: &str, b: &str) -> Ordering {
    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
}

/// The id Discord would give a message made at `secs` (Unix seconds), to compare others with.
pub fn snowflake_at(secs: u64) -> String {
    const DISCORD_EPOCH_MS: u64 = 1_420_070_400_000;
    let ms = secs.saturating_mul(1000).saturating_sub(DISCORD_EPOCH_MS);
    (ms << 22).to_string()
}

/// Announcements in the order they were made: by message, then by place in it.
pub fn in_order(a: &Announcement, b: &Announcement) -> Ordering {
    older(&a.message_id, &b.message_id).then(a.part.cmp(&b.part))
}

/// The same change read twice.
pub fn same(a: &Announcement, b: &Announcement) -> bool {
    a.message_id == b.message_id && a.part == b.part
}

/// `➖ "Work History" has been removed from Core`, with or without the quotes, the emoji or
/// the helper verb; whatever follows the collection on the same line belongs to the note.
static HEADLINE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r#"(?i)^[^\w"“”]*(?:["“”](?P<quoted>[^"“”]+)["“”]|(?P<bare>\w[^"“”\n]*?))\s+"#,
        r"(?:(?:has|have)\s+been\s+|was\s+|were\s+|is\s+|got\s+)?",
        r"(?P<verb>(?:re-?)?added(?:\s+back)?\s+(?:to|into)|removed\s+from|dropped\s+from|cut\s+from)\s+",
        r"(?:the\s+)?(?P<collection>[^<\n.!?:;,()—–]+?)\s*(?:<a?:\w+:\d+>\s*)*",
        r"(?:[.!?:;,—–]\s*(?P<rest>.*?))?\s*$",
    ))
    .unwrap()
});

static UNSAFE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)(?:not|n't|un)\s*safe[^.\n]{0,30}mid[\s-]?(?:save|game|run|playthrough)",
        r"|(?:requires?|needs?)\s+a\s+(?:new|fresh)\s+(?:save|colony|game|run)",
        r"|(?:new|fresh)\s+(?:save|colony|game|run)\s+(?:is\s+)?(?:required|needed)",
        r"|(?:will|may|can|could)\s+break\s+(?:your\s+|existing\s+|current\s+)?(?:saves?|colon(?:y|ies))",
        r"|save[\s-]?breaking|not\s+save[\s-]?(?:safe|compatible)",
    ))
    .unwrap()
});

static SAFE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)safe\s+to\s+(?:add|remove|install|uninstall|drop|enable|disable)",
        r"[^.\n]{0,30}mid[\s-]?(?:save|game|run|playthrough)",
        r"|mid[\s-]?save\s+safe|save[\s-]?safe",
    ))
    .unwrap()
});

fn mid_save(note: &str) -> MidSave {
    if UNSAFE.is_match(note) {
        MidSave::Unsafe
    } else if SAFE.is_match(note) {
        MidSave::Safe
    } else {
        MidSave::NotSaid
    }
}

/// A person named in a post, as Discord writes it: `<@272126043735719941>`.
static PERSON: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<@!?(\d+)>").unwrap());

/// The names of the people a message mentions, by their ids, where Discord gives them. It
/// gives none for a post copied from another server.
fn mentioned(message: &Value) -> HashMap<String, String> {
    let people = message["mentions"].as_array().into_iter().flatten();
    people
        .filter_map(|p| {
            let name = [&p["global_name"], &p["username"]]
                .into_iter()
                .find_map(|n| n.as_str().map(str::trim).filter(|n| !n.is_empty()))?;
            Some((p["id"].as_str()?.to_string(), name.to_string()))
        })
        .collect()
}

/// Roles, channels, a server's own emoji, links' addresses and Markdown's emphasis taken out,
/// so the words can be matched: `<:minus:123> **["Work History"](https://…)** has been removed
/// from Core <:core:456>` reads as `"Work History" has been removed from Core`. A person keeps
/// a name, so "Thanks <@1>!" does not read "Thanks !": the one in `names`, or `@someone`. A
/// single `_` stays: it is as often part of a mod's name as it is emphasis.
fn plain(line: &str, names: &HashMap<String, String>) -> String {
    static MARKUP: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"<@&\d+>|<#\d+>|<a?:\w+:\d+>").unwrap());
    static LINK: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\[([^\]\n]+)\]\(<?https?://[^)\s]+>?\)").unwrap());
    let line = PERSON.replace_all(line, |person: &regex::Captures| {
        match names.get(&person[1]) {
            Some(name) => format!("@{name}"),
            None => "@someone".to_string(),
        }
    });
    let line = MARKUP.replace_all(&line, "");
    let line = LINK.replace_all(&line, "$1");
    line.replace("__", "")
        .replace(['*', '`', '~'], "")
        .trim()
        .trim_start_matches(['>', '#', '-', '•'])
        .trim()
        .to_string()
}

/// A line holding one Markdown link and nothing else.
static ONLY_LINK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[\s>*_-]*\[[^\]\n]+\]\(<?https?://[^)\s]+>?\)[\s*_]*$").unwrap()
});

/// The Workshop id in the first Workshop address of `text`. A bare number is not one: a note
/// may hold any ("over 100000 subscribers").
fn first_id(text: &str) -> Option<String> {
    let addresses = text
        .split_whitespace()
        .filter(|w| w.contains("steamcommunity.com/"));
    addresses.flat_map(workshop::ids_in).next()
}

/// The lines of a post that open a change, each with what its headline says. The author's
/// own words may read like a headline ("…forbidding an area from being added to the home
/// area."), so a line counts only with a link of its own, on it or under it, or with an embed
/// left over to give it one; any other stays with the words above it.
fn headlines<'a>(
    written: &[&str],
    lines: &'a [String],
    embeds: usize,
) -> Vec<(usize, regex::Captures<'a>)> {
    let read: Vec<(usize, regex::Captures)> = lines
        .iter()
        .enumerate()
        .filter_map(|(i, l)| Some((i, HEADLINE.captures(l)?)))
        .collect();
    let mut counts: Vec<bool> = (0..read.len())
        .map(|n| {
            let until = read.get(n + 1).map_or(lines.len(), |(next, _)| *next);
            written[read[n].0..until]
                .iter()
                .any(|l| first_id(l).is_some())
        })
        .collect();
    // An embed stands beside a change that has its link as well, so only those beyond the
    // linked changes can make a change of a line without one: first of a line that names
    // its mod in quotes, as a headline does and the author's own words seldom do.
    let mut spare = embeds.saturating_sub(counts.iter().filter(|c| **c).count());
    for quoted in [true, false] {
        for (n, (_, caps)) in read.iter().enumerate() {
            if spare > 0 && !counts[n] && caps.name("quoted").is_some() == quoted {
                counts[n] = true;
                spare -= 1;
            }
        }
    }
    let kept = read.into_iter().zip(counts).filter(|(_, counts)| *counts);
    kept.map(|(headline, _)| headline).collect()
}

/// The changes a message announces, in its order; none for chatter. A change counts only
/// with a Workshop link, in the text or in an embed, so talk about a change is not one.
pub fn parse_message(message: &Value) -> Vec<Announcement> {
    let Some(id) = message["id"].as_str() else {
        return Vec::new();
    };
    let content = message["content"].as_str().unwrap_or_default();
    let names = mentioned(message);
    let written: Vec<&str> = content.lines().collect();
    let lines: Vec<String> = written.iter().map(|l| plain(l, &names)).collect();
    let embeds: Vec<String> = message["embeds"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| first_id(e["url"].as_str()?))
        .collect();
    let starts = headlines(&written, &lines, embeds.len());
    let mut found = Vec::new();
    for (n, (at, caps)) in starts.iter().enumerate() {
        let until = starts.get(n + 1).map_or(lines.len(), |(next, _)| *next);
        let block = &lines[at + 1..until];
        let block_written = &written[at + 1..until];
        let title = caps
            .name("quoted")
            .or_else(|| caps.name("bare"))
            .map_or("", |m| m.as_str())
            .trim()
            .to_string();
        // The link the headline itself carries, as written; else the one in its own lines;
        // else, for a post with one change, the embed's.
        let linked =
            first_id(written[*at]).or_else(|| block_written.iter().find_map(|l| first_id(l)));
        let workshop_id = linked.or_else(|| match starts.len() {
            1 => embeds.first().cloned(),
            _ => embeds.get(n).cloned(),
        });
        if workshop_id.is_none() || title.is_empty() {
            continue;
        }
        let mut words: Vec<&str> = caps.name("rest").map(|m| m.as_str()).into_iter().collect();
        // A line that is only the mod's link is not part of the note.
        let only_link = |written: &str| {
            first_id(written).is_some()
                && (written.split_whitespace().count() == 1 || ONLY_LINK.is_match(written))
        };
        words.extend(
            block
                .iter()
                .zip(block_written)
                .filter(|(_, written)| !only_link(written))
                .map(|(line, _)| line.as_str()),
        );
        let note = words.join("\n").trim().to_string();
        let added = caps["verb"].to_lowercase().contains("added");
        found.push(Announcement {
            message_id: id.to_string(),
            part: n as u32,
            at: message["timestamp"]
                .as_str()
                .unwrap_or_default()
                .to_string(),
            change: if added {
                Change::Added
            } else {
                Change::Removed
            },
            title,
            workshop_id,
            collection: caps["collection"].trim().to_string(),
            mid_save: mid_save(&note),
            note,
        });
    }
    found
}

/// Every announcement in Discord's answer, oldest first.
pub fn parse_messages(json: &str) -> Result<Vec<Announcement>, Error> {
    let root: Value = serde_json::from_str(json)
        .map_err(|e| Error::format(said!("Discord's answer is not JSON: {}", e)))?;
    let list = root
        .as_array()
        .ok_or_else(|| Error::format(said!("Discord's answer has no messages")))?;
    let mut found: Vec<Announcement> = list.iter().flat_map(parse_message).collect();
    found.sort_by(in_order);
    Ok(found)
}

/// The newest message id in one page of Discord's answer, announcement or not.
fn newest_in(json: &str) -> Option<String> {
    let root: Value = serde_json::from_str(json).ok()?;
    root.as_array()?
        .iter()
        .filter_map(|m| m["id"].as_str())
        .max_by(|a, b| older(a, b))
        .map(String::from)
}

fn oldest_in(json: &str) -> Option<String> {
    let root: Value = serde_json::from_str(json).ok()?;
    root.as_array()?
        .iter()
        .filter_map(|m| m["id"].as_str())
        .min_by(|a, b| older(a, b))
        .map(String::from)
}

fn count_in(json: &str) -> usize {
    serde_json::from_str::<Value>(json)
        .ok()
        .and_then(|v| v.as_array().map(Vec::len))
        .unwrap_or(0)
}

/// Asks for one page of a channel: `(after, before)`.
pub type AskPage<'a> = dyn FnMut(Option<&str>, Option<&str>) -> Result<String, Error> + 'a;

const PAGE: usize = 100;
/// Pages read on a first look, going back in time.
const FIRST_PAGES: usize = 5;
/// Pages read after the last one seen, going forward.
const MOST_PAGES: usize = 20;

/// Reads pages of a channel: `ask(after, before)` gives one page of Discord's answer.
/// Network-free, so it is tested; [`fetch`] gives it Discord.
pub fn read_channel(since: Option<&str>, ask: &mut AskPage) -> Result<Vec<Announcement>, Error> {
    let mut found = Vec::new();
    match since {
        Some(since) => {
            let mut after = since.to_string();
            for _ in 0..MOST_PAGES {
                let page = ask(Some(&after), None)?;
                found.extend(parse_messages(&page)?);
                let full = count_in(&page) >= PAGE;
                match newest_in(&page) {
                    Some(newest) if full => after = newest,
                    _ => break,
                }
            }
        }
        None => {
            let mut before: Option<String> = None;
            for _ in 0..FIRST_PAGES {
                let page = ask(None, before.as_deref())?;
                found.extend(parse_messages(&page)?);
                let full = count_in(&page) >= PAGE;
                match oldest_in(&page) {
                    Some(oldest) if full => before = Some(oldest),
                    _ => break,
                }
            }
        }
    }
    found.sort_by(in_order);
    found.dedup_by(|a, b| same(a, b));
    Ok(found)
}

/// Blocks on the network. `token` is the player's own bot's; `channel` the id of the channel
/// in the player's server that follows the pack's announcements.
pub fn fetch(token: &str, channel: &str, since: Option<&str>) -> Result<Vec<Announcement>, Error> {
    if channel.is_empty() || !channel.chars().all(|c| c.is_ascii_digit()) {
        return Err(Error::refused(said!(
            "The Discord channel id is a number, such as 1234567890123456789"
        )));
    }
    let agent = crate::base::web::agent(crate::base::web::ANSWER);
    let user_agent = concat!(
        "DiscordBot (https://github.com/TheForgotten69/RimStack, ",
        env!("CARGO_PKG_VERSION"),
        ")"
    );
    let mut ask = |after: Option<&str>, before: Option<&str>| -> Result<String, Error> {
        let mut url =
            format!("https://discord.com/api/v10/channels/{channel}/messages?limit={PAGE}");
        if let Some(after) = after {
            url.push_str(&format!("&after={after}"));
        }
        if let Some(before) = before {
            url.push_str(&format!("&before={before}"));
        }
        let answer = agent
            .get(&url)
            .header("Authorization", &format!("Bot {}", token.trim()))
            .header("User-Agent", user_agent)
            .call();
        let mut response = match answer {
            Ok(r) => r,
            Err(ureq::Error::StatusCode(401)) => {
                return Err(Error::refused(said!("Discord refused the bot's token")));
            }
            Err(ureq::Error::StatusCode(403)) => {
                return Err(Error::refused(said!(
                    "The bot cannot read that channel: give it View Channel and Read Message History there"
                )));
            }
            Err(ureq::Error::StatusCode(404)) => {
                return Err(Error::refused(said!("Discord has no channel with that id")));
            }
            Err(e) => {
                return Err(Error::network(said!("Discord could not be asked: {}", e)));
            }
        };
        crate::base::web::read_text(&mut response, 16 * 1024 * 1024)
            .map_err(|e| Error::network(said!("Discord could not be asked: {}", e)))
    };
    read_channel(since, &mut ask)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn removed() -> Value {
        json!({
            "id": "1311111111111111111",
            "timestamp": "2026-12-02T06:59:00+00:00",
            "content": "<@&123456789012345678>\n➖ **\"Work History\"** has been removed from Core <:progression:1200000000000000000>\nhttps://steamcommunity.com/sharedfiles/filedetails/?id=3727287885\n\nWas not very interesting or useful enough to warrant its placement on the colonist tabs, and isn't going to survive the global UI retheme going on right now. Safe to remove midsave from my experience.",
            "embeds": [{"title": "Work History", "url": "https://steamcommunity.com/sharedfiles/filedetails/?id=3727287885"}]
        })
    }

    fn one(message: &Value) -> Announcement {
        let mut all = parse_message(message);
        assert_eq!(all.len(), 1, "{all:?}");
        all.remove(0)
    }

    #[test]
    fn a_removal_gives_the_mod_its_collection_and_the_authors_note() {
        let a = one(&removed());
        assert_eq!(a.change, Change::Removed);
        assert_eq!(a.title, "Work History");
        assert_eq!(a.collection, "Core");
        assert_eq!(a.workshop_id.as_deref(), Some("3727287885"));
        assert!(a.note.starts_with("Was not very interesting"));
        assert!(a.note.ends_with("from my experience."));
        assert_eq!(a.mid_save, MidSave::Safe);
        assert_eq!(a.at, "2026-12-02T06:59:00+00:00");
        assert_eq!(a.part, 0);
    }

    #[test]
    fn an_addition_with_curly_quotes_and_the_link_only_in_the_embed() {
        let m = json!({
            "id": "5",
            "content": "➕ “Colonist Bar Dividers” has been added to Core\n\nNeeds a new colony, it breaks the bar otherwise.",
            "embeds": [{"url": "https://steamcommunity.com/sharedfiles/filedetails/?id=3612345678"}]
        });
        let a = one(&m);
        assert_eq!(a.change, Change::Added);
        assert_eq!(a.title, "Colonist Bar Dividers");
        assert_eq!(a.workshop_id.as_deref(), Some("3612345678"));
        assert_eq!(a.mid_save, MidSave::Unsafe);
        assert_eq!(a.note, "Needs a new colony, it breaks the bar otherwise.");
    }

    #[test]
    fn other_wordings_are_read_too() {
        let link = "https://steamcommunity.com/sharedfiles/filedetails/?id=3600000001";
        let cases = [
            (
                "➕ **Dubs Paint Shop** added to Content",
                "Dubs Paint Shop",
                Change::Added,
                "Content",
            ),
            (
                "\"Pick Up And Haul\" was re-added to Core!",
                "Pick Up And Haul",
                Change::Added,
                "Core",
            ),
            (
                "\"VFE - Art\" has been added back to the Cosmetics",
                "VFE - Art",
                Change::Added,
                "Cosmetics",
            ),
            (
                "➖ \"Rim_Hud\" was dropped from Core",
                "Rim_Hud",
                Change::Removed,
                "Core",
            ),
        ];
        for (line, title, change, collection) in cases {
            let m = json!({"id": "9", "content": format!("{line}\n{link}")});
            let a = one(&m);
            assert_eq!(
                (a.title.as_str(), a.change, a.collection.as_str()),
                (title, change, collection),
                "{line}"
            );
        }
    }

    #[test]
    fn a_servers_own_emoji_and_markdown_links_do_not_hide_a_change() {
        let m = json!({
            "id": "12",
            "content": "<@&1>\n<:minus:1200000000000000001> **[\"Work History\"](https://steamcommunity.com/sharedfiles/filedetails/?id=3727287885)** has been removed from Core <:core:1200000000000000002>\nSafe to remove midsave."
        });
        let a = one(&m);
        assert_eq!(
            (a.title.as_str(), a.change, a.collection.as_str()),
            ("Work History", Change::Removed, "Core")
        );
        assert_eq!(a.workshop_id.as_deref(), Some("3727287885"));
        assert_eq!(a.note, "Safe to remove midsave.");
        assert_eq!(a.mid_save, MidSave::Safe);

        let m = json!({
            "id": "13",
            "content": "> <a:plus:1200000000000000003> \"Colonist Bar Dividers\" has been added to Content\n[Workshop page](<https://steamcommunity.com/sharedfiles/filedetails/?id=3612345678>)\nNot safe to add mid-save."
        });
        let a = one(&m);
        assert_eq!(
            (a.title.as_str(), a.change, a.collection.as_str()),
            ("Colonist Bar Dividers", Change::Added, "Content")
        );
        assert_eq!(a.workshop_id.as_deref(), Some("3612345678"));
        assert_eq!(a.note, "Not safe to add mid-save.");
        assert_eq!(a.mid_save, MidSave::Unsafe);
    }

    #[test]
    fn a_note_on_the_headline_or_above_the_link_is_kept() {
        let m = json!({
            "id": "10",
            "content": "➖ \"Work History\" has been removed from Core. Save-breaking, wait for a new colony.\nIt clashes with the retheme.\nhttps://steamcommunity.com/sharedfiles/filedetails/?id=3727287885"
        });
        let a = one(&m);
        assert_eq!(a.collection, "Core");
        assert_eq!(
            a.note,
            "Save-breaking, wait for a new colony.\nIt clashes with the retheme."
        );
        assert_eq!(a.mid_save, MidSave::Unsafe);
    }

    #[test]
    fn several_changes_in_one_post_each_keep_their_own_link_and_note() {
        let m = json!({
            "id": "11",
            "content": "➕ \"A\" has been added to Core\nhttps://steamcommunity.com/sharedfiles/filedetails/?id=1111111\nSafe to add midsave.\n➖ \"B\" has been removed from Core\nhttps://steamcommunity.com/sharedfiles/filedetails/?id=2222222"
        });
        let all = parse_message(&m);
        let summary: Vec<(&str, Change, Option<&str>, MidSave, u32)> = all
            .iter()
            .map(|a| {
                (
                    a.title.as_str(),
                    a.change,
                    a.workshop_id.as_deref(),
                    a.mid_save,
                    a.part,
                )
            })
            .collect();
        assert_eq!(
            summary,
            vec![
                ("A", Change::Added, Some("1111111"), MidSave::Safe, 0),
                ("B", Change::Removed, Some("2222222"), MidSave::NotSaid, 1),
            ]
        );
    }

    /// Progression's own post of 2026-11-14, as its bot writes it, and as it reads once its
    /// author has edited it: the edit takes the link's line out.
    fn never_home(link: bool) -> Value {
        let link = match link {
            true => "https://steamcommunity.com/sharedfiles/filedetails/?id=3839235856\n",
            false => "",
        };
        json!({
            "id": "1571117832609996891",
            "content": format!("<@&1253583807345328129>\n<:Add:1361156530585735180> **\"Never Home Area\"** has been added to Core <:Core:1460119491164897421>\n{link}\nAdds new zone options for permanantly forbidding an area from being added to the home area. 0.00ms average overhead. Enjoy!"),
            "embeds": [{"type": "rich", "title": "Never Home Area", "url": "https://steamcommunity.com/sharedfiles/filedetails/?id=3839235856"}]
        })
    }

    #[test]
    fn the_authors_words_that_read_like_a_headline_stay_in_the_note() {
        for link in [true, false] {
            let a = one(&never_home(link));
            assert_eq!(a.title, "Never Home Area", "{link}");
            assert_eq!(a.workshop_id.as_deref(), Some("3839235856"), "{link}");
            assert_eq!(
                a.note,
                "Adds new zone options for permanantly forbidding an area from being added to the home area. 0.00ms average overhead. Enjoy!",
                "{link}"
            );
        }
    }

    #[test]
    fn two_changes_with_an_embed_each_and_no_link_are_both_read() {
        let m = json!({
            "id": "14",
            "content": "➕ \"A\" has been added to Core\nIt was removed from the Workshop once.\n➖ \"B\" has been removed from Core",
            "embeds": [
                {"url": "https://steamcommunity.com/sharedfiles/filedetails/?id=1111111"},
                {"url": "https://steamcommunity.com/sharedfiles/filedetails/?id=2222222"}
            ]
        });
        let all = parse_message(&m);
        let read: Vec<(&str, Option<&str>, &str)> = all
            .iter()
            .map(|a| (a.title.as_str(), a.workshop_id.as_deref(), a.note.as_str()))
            .collect();
        // The embeds go to the lines that name a mod in quotes before any other.
        assert_eq!(
            read,
            vec![
                (
                    "A",
                    Some("1111111"),
                    "It was removed from the Workshop once."
                ),
                ("B", Some("2222222"), ""),
            ]
        );
    }

    #[test]
    fn a_person_thanked_keeps_a_name() {
        let post = |mentions: Value| {
            json!({
                "id": "15",
                "content": "<@&1253583807345328129>\n<:Add:1> **\"Dynamic Spacefarer Policy\"** has been added to Core <:Core:2>\nhttps://steamcommunity.com/sharedfiles/filedetails/?id=3829638797\n\nSimple improvement from <@272126043735719941>. Thanks <@!635963902441553931>! See <#1392662695005655100>.",
                "mentions": mentions
            })
        };
        // A post copied from the pack's server names nobody.
        let copied = one(&post(json!([])));
        assert_eq!(
            copied.note,
            "Simple improvement from @someone. Thanks @someone! See ."
        );
        let named = one(&post(json!([
            {"id": "272126043735719941", "username": "ferny_", "global_name": "Ferny"},
            {"id": "635963902441553931", "username": "lucius", "global_name": null}
        ])));
        assert_eq!(
            named.note,
            "Simple improvement from @Ferny. Thanks @lucius! See ."
        );
    }

    #[test]
    fn a_number_in_the_note_is_not_the_mods_address() {
        let m = json!({
            "id": "16",
            "content": "<:Add:1> **\"Milky Way\"** has been added to Core <:Core:2>\n\nOver 100000 subscribers already.",
            "embeds": [{"url": "https://steamcommunity.com/sharedfiles/filedetails/?id=3773448562"}]
        });
        let a = one(&m);
        assert_eq!(a.workshop_id.as_deref(), Some("3773448562"));
        assert_eq!(a.note, "Over 100000 subscribers already.");
    }

    #[test]
    fn chatter_is_not_an_announcement_and_silence_on_saves_is_kept_as_such() {
        let chat = json!({"id": "6", "content": "its not as bad as it used to be"});
        assert_eq!(parse_message(&chat), vec![]);
        let talk = json!({"id": "8", "content": "I think that was removed from Core last week"});
        assert_eq!(parse_message(&talk), vec![], "no link, no change");
        let quiet = json!({"id": "7", "content": "\"X\" has been added to Extras\nhttps://steamcommunity.com/sharedfiles/filedetails/?id=1234567"});
        let a = one(&quiet);
        assert_eq!(a.collection, "Extras");
        assert_eq!(a.mid_save, MidSave::NotSaid);
        assert_eq!(a.note, "");
    }

    #[test]
    fn a_time_becomes_the_id_of_a_message_made_then() {
        // Discord's own example: 175928847299117063 was made 2016-04-30 11:18:25.796 UTC.
        let made = 1_462_015_105;
        assert!(older(&snowflake_at(made), "175928847299117063").is_lt());
        assert!(older(&snowflake_at(made + 1), "175928847299117063").is_gt());
        assert_eq!(snowflake_at(0), "0");
    }

    #[test]
    fn snowflakes_order_by_length_first() {
        assert!(older("99", "100").is_lt());
        assert!(older("200", "100").is_gt());
    }

    fn page(ids: std::ops::Range<u64>) -> String {
        let list: Vec<Value> = ids
            .rev()
            .map(|i| json!({"id": i.to_string(), "content": format!("\"M{i}\" has been added to Core\nhttps://steamcommunity.com/sharedfiles/filedetails/?id={}", 1000000 + i)}))
            .collect();
        serde_json::to_string(&list).unwrap()
    }

    #[test]
    fn a_first_look_goes_back_page_by_page_and_later_looks_go_forward_from_the_last() {
        let mut asked = Vec::new();
        let mut ask = |after: Option<&str>, before: Option<&str>| {
            asked.push((after.map(String::from), before.map(String::from)));
            Ok(match (after, before) {
                (None, None) => page(1000..1100),
                (None, Some("1000")) => page(950..1000),
                (Some("1099"), None) => page(1100..1200),
                (Some("1199"), None) => page(1200..1203),
                _ => "[]".to_string(),
            })
        };
        let first = read_channel(None, &mut ask).unwrap();
        assert_eq!(first.len(), 150);
        assert_eq!(first[0].message_id, "950");
        let later = read_channel(Some("1099"), &mut ask).unwrap();
        assert_eq!(later.len(), 103);
        assert_eq!(later.last().unwrap().message_id, "1202");
        assert_eq!(asked.len(), 4);
    }
}
