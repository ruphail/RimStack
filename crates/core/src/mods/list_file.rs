//! Lists of mods as files: `ModsConfig.xml` and what RimSort saves (`activeMods`), the game's own
//! `ModLists/*.rml` (`modList/ids`), a save (`meta/modIds`), RimStack's JSON, and text.

use crate::base::error::{Error, Result};
use crate::mods::share;
use crate::said;
use roxmltree::{Document, Node};

fn ids_of(list: Node) -> Vec<String> {
    list.children()
        .filter(|n| n.tag_name().name().eq_ignore_ascii_case("li"))
        .filter_map(|n| n.text())
        .map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty())
        .collect()
}

fn in_xml(text: &str) -> Result<Vec<String>> {
    let doc = Document::parse(text).map_err(|e| Error::format(said!("malformed XML: {}", e)))?;
    let element = |name: &str, under: Option<&str>| {
        doc.descendants().find(|n| {
            let parent = || n.parent_element().map(|p| p.tag_name().name());
            n.tag_name().name().eq_ignore_ascii_case(name)
                && under.is_none_or(|under| parent().is_some_and(|p| p.eq_ignore_ascii_case(under)))
        })
    };
    let list = element("activeMods", None)
        .or_else(|| element("ids", Some("modList")))
        .or_else(|| element("modIds", Some("meta")));
    Ok(list.map(ids_of).unwrap_or_default())
}

fn in_json(text: &str) -> Option<Vec<String>> {
    let root: serde_json::Value = serde_json::from_str(text).ok()?;
    let ids = root.get("ids")?.as_array()?.iter();
    Some(ids.filter_map(|id| id.as_str().map(String::from)).collect())
}

/// The package ids of the mods listed, in order; none is a failure.
pub fn read(text: &str) -> Result<Vec<String>> {
    let text = text.trim_start_matches('\u{feff}').trim_start();
    let found = match text.chars().next() {
        Some('<') => in_xml(text)?,
        Some('{') => in_json(text).unwrap_or_else(|| share::ids_in(text)),
        _ => share::ids_in(text),
    };
    match found.is_empty() {
        true => Err(Error::format(said!("No mod list found in this file"))),
        false => Ok(found),
    }
}

/// As the game writes `ModsConfig.xml`.
pub fn written_as_xml(game_version: &str, ids: &[String]) -> String {
    let escaped = |text: &str| text.replace('&', "&amp;").replace('<', "&lt;");
    let items = |ids: &mut dyn Iterator<Item = &String>| -> String {
        ids.map(|id| format!("    <li>{}</li>\n", escaped(id)))
            .collect()
    };
    let expansion = |id: &&String| id.to_lowercase().starts_with("ludeon.rimworld.");
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<ModsConfigData>\n  <version>{}</version>\n  <activeMods>\n{}  </activeMods>\n  <knownExpansions>\n{}  </knownExpansions>\n</ModsConfigData>\n",
        escaped(game_version),
        items(&mut ids.iter().filter(|id| !id.is_empty())),
        items(&mut ids.iter().filter(expansion)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rimworld::modsconfig;

    const IDS: [&str; 3] = ["ann.lib", "ludeon.rimworld", "ludeon.rimworld.royalty"];

    #[test]
    fn a_list_is_read_from_each_kind_of_file_that_holds_one() {
        let lis: String = IDS.iter().map(|id| format!("<li>{id}</li>")).collect();
        for text in [
            format!(
                "\u{feff}<?xml version=\"1.0\"?><ModsConfigData><activeMods>{lis}</activeMods><knownExpansions><li>x.y</li></knownExpansions></ModsConfigData>"
            ),
            format!(
                "<savedModList><meta><modIds><li>old.one</li></modIds></meta><modList><ids>{lis}</ids><names><li>Lib</li></names></modList></savedModList>"
            ),
            format!(
                "<savegame><meta><gameVersion>1.6</gameVersion><modIds>{lis}</modIds></meta><game/></savegame>"
            ),
            serde_json::json!({ "name": "Mine", "ids": IDS }).to_string(),
            format!(
                "Lib [{}][No url specified]\n{}\n{}\n",
                IDS[0], IDS[1], IDS[2]
            ),
        ] {
            assert_eq!(read(&text).unwrap(), IDS, "{text}");
        }
    }

    #[test]
    fn a_file_with_no_list_is_refused() {
        for text in ["", "just words", "<Defs/>", "<Defs", "{\"a\":1}"] {
            assert!(read(text).is_err(), "{text}");
        }
    }

    #[test]
    fn the_xml_written_is_a_mods_config_that_reads_back_the_same() {
        let mut ids = IDS.map(String::from).to_vec();
        ids.push("a&b.<c".into());
        let text = written_as_xml("1.6.4871 rev598", &ids);
        let config = modsconfig::parse(&text).unwrap();
        assert_eq!(config.version.as_deref(), Some("1.6.4871 rev598"));
        assert_eq!(config.active, ids);
        assert_eq!(config.known_expansions, ["ludeon.rimworld.royalty"]);
        assert_eq!(read(&text).unwrap(), ids);
    }
}
