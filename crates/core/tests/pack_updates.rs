//! The announcements parser against Progression's own #pack-updates: every post of a month,
//! as Discord gives them to a bot in a server that follows the channel.

use rimstack_core::sources::pack::announce::{Announcement, Change, MidSave, parse_messages};
use serde_json::{Value, json};

const POSTS: &str = include_str!("data/pack_updates.tsv");

const LINK: &str = "https://steamcommunity.com/sharedfiles/filedetails/?id=";

struct Post {
    id: String,
    change: Change,
    collection: String,
    /// The mod's address stands on a line of its own; an edited post keeps it in the embed only.
    link: bool,
    workshop_id: String,
    title: String,
    note: String,
}

/// `#N` stands for N characters of the author's words.
fn note(written: &str) -> String {
    let Some(length) = written
        .strip_prefix('#')
        .and_then(|n| n.parse::<usize>().ok())
    else {
        return written.to_string();
    };
    let words = "Fits the look of the other menus and costs nothing to run. Enjoy! ";
    let filled: String = words.chars().cycle().take(length).collect();
    filled.trim().to_string()
}

fn posts() -> Vec<Post> {
    POSTS
        .lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            assert_eq!(f.len(), 7, "{l}");
            Post {
                id: f[0].to_string(),
                change: match f[1] {
                    "added" => Change::Added,
                    "removed" => Change::Removed,
                    other => panic!("{other}"),
                },
                collection: f[2].to_string(),
                link: f[3] == "link",
                workshop_id: f[4].to_string(),
                title: f[5].to_string(),
                note: note(f[6]),
            }
        })
        .collect()
}

/// The post as the pack's bot writes it: the role it notifies, the headline between the
/// server's own emoji, the mod's address, an empty line and the author's words.
fn message(p: &Post) -> Value {
    let (sign, verb) = match p.change {
        Change::Added => ("<:Add:1361156530585735180>", "added to"),
        Change::Removed => ("<:Remove:1361156560738586732>", "removed from"),
    };
    let badge = match p.collection.as_str() {
        "Core" => "<:Core:1460119491164897421>",
        "Content" => "<:Content:1460119511582773370>",
        _ => "<:Cosmetic:1460119526753570846>",
    };
    let address = format!("{LINK}{}", p.workshop_id);
    let mut content = format!(
        "<@&1253583807345328129>\n{sign} **\"{}\"** has been {verb} {} {badge}\n",
        p.title, p.collection
    );
    if p.link {
        content.push_str(&address);
        content.push('\n');
    }
    content.push('\n');
    content.push_str(&p.note);
    json!({
        "id": p.id,
        "type": 0,
        "flags": 2,
        "timestamp": "2026-11-14T11:01:21.252000+00:00",
        "content": content,
        "mentions": [],
        "mention_roles": [],
        "embeds": [{
            "type": "rich",
            "title": p.title,
            "url": address,
            "fields": [{"name": "Author", "value": "Steam ID 76561197993241659"}]
        }]
    })
}

/// What the channel holds beside its changes.
fn chatter() -> Vec<Value> {
    vec![
        json!({"id": "1575302104354922557", "type": 0, "flags": 2, "embeds": [],
            "content": "I just moved **Scattered Stones** from Core to Cosmetics, works better in that pack."}),
        json!({"id": "1578190931520126977", "type": 0, "flags": 2, "embeds": [],
            "content": "# Major reorganization,\nHey folks. I just did a full reorganization of all three packs, to make their criteria more strict.\n\nThe **only** mods that were actually removed from all three packs are listed above, which are ones that were obsolete.\n\n- <:Core:1460119491164897421> Core - Now is significantly stripped down, excess moved to the other two packs,\n- <:Content:1460119511582773370> Content - Now contains anything that adds tangible content,\n- <:Cosmetic:1460119526753570846> Cosmetics - Now contains all retextures/sound/music content,\n"}),
        json!({"id": "1578190959093620891", "type": 0, "flags": 2, "embeds": [],
            "content": "<@&1253583807345328129>"}),
        json!({"id": "1578191174882033694", "type": 18, "flags": 0, "embeds": [],
            "content": "Discussion on Major Reorganization"}),
    ]
}

/// A copied post names nobody: the people its author thanks read as `@someone`.
fn as_read(note: &str) -> String {
    let mut read = String::new();
    let mut rest = note;
    while let Some(at) = rest.find("<@") {
        let Some(end) = rest[at..].find('>') else {
            break;
        };
        read.push_str(&rest[..at]);
        read.push_str("@someone");
        rest = &rest[at + end + 1..];
    }
    read + rest
}

fn read(posts: &[Post]) -> Vec<Announcement> {
    // Discord gives a page newest first.
    let mut page: Vec<Value> = posts.iter().map(message).chain(chatter()).collect();
    page.reverse();
    parse_messages(&serde_json::to_string(&page).unwrap()).unwrap()
}

#[test]
fn every_post_of_a_month_is_read_as_the_change_it_announces() {
    let posts = posts();
    assert_eq!(posts.len(), 126);
    let read = read(&posts);
    let mut wrong = Vec::new();
    for p in &posts {
        let found: Vec<&Announcement> = read.iter().filter(|a| a.message_id == p.id).collect();
        let right = found.len() == 1
            && found[0].change == p.change
            && found[0].title == p.title
            && found[0].collection == p.collection
            && found[0].workshop_id.as_deref() == Some(p.workshop_id.as_str())
            && found[0].note == as_read(&p.note);
        if !right {
            wrong.push(format!("{} {:?}: {found:#?}", p.id, p.title));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {}:\n{}",
        wrong.len(),
        posts.len(),
        wrong.join("\n")
    );
    assert_eq!(read.len(), posts.len(), "chatter is not a change");
}

#[test]
fn the_authors_word_on_saves_is_read_where_it_is_given_and_not_guessed_elsewhere() {
    let read = read(&posts());
    let said: Vec<(&str, MidSave)> = read
        .iter()
        .filter(|a| a.mid_save != MidSave::NotSaid)
        .map(|a| (a.title.as_str(), a.mid_save))
        .collect();
    assert_eq!(said, vec![("Work History", MidSave::Safe)]);
}
