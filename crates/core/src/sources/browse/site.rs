//! Steam's own Workshop page, which searches without a key. Its results are JSON in the page's
//! `<script id="valve-ssr-data">`, where `renderContext.queryData` is JSON again, in a text; the
//! query there whose key starts with `workshop_browse` holds them.

use super::{Browse, Catalog, Request, Sort};
use crate::base::error::Error;
use crate::rimworld::paths::APP_ID;
use crate::rimworld::workshop::{self, Details, number};
use crate::rimworld::workshopindex::{Entry, Index};
use crate::rimworld::workshopsearch::{Counts, Page};
use crate::said;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

const URL: &str = "https://steamcommunity.com/workshop/browse/";

/// What the page gives when more are asked for (seen 2026-12-22).
const PER_PAGE: usize = 30;

pub type Asked = Vec<(&'static str, String)>;

pub trait Pages: Send + Sync {
    fn page(&self, asked: &Asked) -> Result<String, Error>;
    fn details(&self, ids: &[String]) -> Result<Vec<Details>, Error>;
}

pub struct Online;

impl Pages for Online {
    fn page(&self, asked: &Asked) -> Result<String, Error> {
        use crate::base::web;
        let asked = asked.iter().map(|(name, value)| (*name, value.as_str()));
        let mut answer = web::community_agent()
            .get(URL)
            .query_pairs(asked)
            .call()
            .map_err(web::steam_failed)?;
        let status = answer.status();
        if !status.is_success() {
            return Err(web::steam_failed(status));
        }
        web::read_text(&mut answer, web::MOST_STEAM_ANSWER).map_err(web::steam_failed)
    }

    fn details(&self, ids: &[String]) -> Result<Vec<Details>, Error> {
        workshop::fetch_details(ids)
    }
}

struct Found {
    total: usize,
    entries: Vec<Entry>,
}

fn results_in(page: &str) -> Option<Value> {
    let (_, data) = page.split_once("id=\"valve-ssr-data\"")?;
    let (data, _) = data.split_once('>')?.1.split_once("</script>")?;
    let data: Value = serde_json::from_str(data).ok()?;
    let queries = data.pointer("/renderContext/queryData")?.as_str()?;
    let mut queries: Value = serde_json::from_str(queries).ok()?;
    let browse = queries["queries"]
        .as_array_mut()?
        .iter_mut()
        .find(|query| query["queryKey"][0] == "workshop_browse")?;
    Some(browse["state"]["data"].take())
}

fn read(page: &str) -> Result<Found, Error> {
    let unread = || Error::format(said!("Steam returned no file list"));
    let data = results_in(page).ok_or_else(unread)?;
    let total = data
        .get("total_count")
        .and_then(number)
        .ok_or_else(unread)?;
    let makers: HashMap<&str, &str> = data["creator_player_link_details"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|maker| {
            let maker = &maker["public_data"];
            Some((maker["steamid"].as_str()?, maker["persona_name"].as_str()?))
        })
        .collect();
    let files = data["results"].as_array().into_iter().flatten();
    let entries = files
        .filter_map(workshop::details_of)
        .map(|details| Entry {
            author: makers.get(details.creator.as_str()).map(|m| m.to_string()),
            ..Entry::of(&details)
        })
        .collect();
    Ok(Found {
        total: total as usize,
        entries,
    })
}

fn asked_of(request: &Request) -> Asked {
    let Request {
        query,
        filters,
        sort,
        ..
    } = request;
    let words: Vec<&str> = query
        .words
        .iter()
        .chain(&query.authors)
        .map(String::as_str)
        .collect();
    let sorted = match sort {
        Sort::Relevance if words.is_empty() => "toprated",
        Sort::Relevance => "textsearch",
        Sort::Trending { .. } => "trend",
        Sort::MostSubscribed => "totaluniquesubscribers",
        Sort::MostRecent => "mostrecent",
        Sort::LastUpdated => "lastupdated",
    };
    let mut asked = vec![
        ("appid", APP_ID.to_string()),
        ("section", "readytouseitems".to_string()),
        ("browsesort", sorted.to_string()),
    ];
    if !words.is_empty() {
        asked.push(("searchtext", words.join(" ")));
    }
    if let Sort::Trending { days } = sort {
        asked.push(("days", days.to_string()));
    }
    let tag = |name| move |tag: &String| (name, super::capitalised(tag));
    let wanted = filters.include_tags.iter().chain(&query.tags);
    asked.extend(wanted.map(tag("requiredtags[]")));
    asked.extend(filters.exclude_tags.iter().map(tag("excludedtags[]")));
    asked
}

/// The page tells neither what a mod requires nor its DLC, and leaves incompatible items out.
fn only_the_index_knows(request: &Request) -> bool {
    let (query, filters) = (&request.query, &request.filters);
    !query.requires.is_empty()
        || !query.dlc.is_empty()
        || !filters.include_dlc.is_empty()
        || !filters.exclude_dlc.is_empty()
        || filters.owned_dlc.is_some()
        || filters.show_incompatible
}

pub struct Site {
    pages: Arc<dyn Pages>,
    index: Option<Arc<Index>>,
    seen: Mutex<HashMap<String, Entry>>,
}

impl Site {
    pub fn new(pages: Arc<dyn Pages>, index: Option<Arc<Index>>) -> Self {
        Site {
            pages,
            index,
            seen: Mutex::default(),
        }
    }

    fn seen(&self) -> MutexGuard<'_, HashMap<String, Entry>> {
        self.seen.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn learn(&self, entries: impl IntoIterator<Item = Entry>) {
        let entries = entries.into_iter().map(|entry| (entry.id.clone(), entry));
        self.seen().extend(entries);
    }

    fn kept(&self, request: &Request) -> Option<Page> {
        let index = self.index.as_ref()?;
        Some(index.search(
            &request.query,
            &request.filters,
            super::order_of(request.sort),
            request.offset,
            request.count,
        ))
    }

    fn by_ids(&self, request: &Request) -> Result<Page, Error> {
        let ids = &request.query.ids;
        let unknown: Vec<String> = ids
            .iter()
            .filter(|id| self.entry(id).is_none())
            .cloned()
            .collect();
        if !unknown.is_empty() {
            let found = self.pages.details(&unknown)?;
            self.learn(found.iter().map(Entry::of));
        }
        let mut known = ids.clone();
        known.retain(|id| self.entry(id).is_some());
        Ok(Page {
            total: known.len(),
            ids: known
                .into_iter()
                .skip(request.offset)
                .take(request.count)
                .collect(),
        })
    }
}

impl Browse for Site {
    fn search(&self, request: &Request) -> Result<Page, Error> {
        if only_the_index_knows(request)
            && let Some(page) = self.kept(request)
        {
            return Ok(page);
        }
        if !request.query.ids.is_empty() {
            return self.by_ids(request);
        }
        let asked = asked_of(request);
        let wanted = request.offset.saturating_add(request.count);
        let mut at = request.offset / PER_PAGE;
        let mut ids: Vec<String> = Vec::new();
        let total = loop {
            at += 1;
            let mut asked = asked.clone();
            asked.push(("p", at.to_string()));
            let found = read(&self.pages.page(&asked)?)?;
            let ended = found.entries.is_empty() || at * PER_PAGE >= wanted.min(found.total);
            ids.extend(found.entries.iter().map(|entry| entry.id.clone()));
            self.learn(found.entries);
            if ended {
                break found.total;
            }
        };
        // Steam does not search package ids; the index does.
        if total == 0
            && let Some(page) = self.kept(request)
        {
            return Ok(page);
        }
        let installed = request.filters.installed.as_deref().unwrap_or_default();
        Ok(Page {
            ids: ids
                .into_iter()
                .skip(request.offset % PER_PAGE)
                .take(request.count)
                .filter(|id| !installed.contains(id))
                .collect(),
            total,
        })
    }

    fn details(&self, ids: &[String]) -> Result<Vec<Details>, Error> {
        self.pages.details(ids)
    }

    /// What the page said is newer than the index, which alone knows the rest.
    fn entry(&self, id: &str) -> Option<Entry> {
        let known = self.index.as_ref().and_then(|index| index.get(id));
        let Some(seen) = self.seen().get(id).cloned() else {
            return known;
        };
        Some(match known {
            Some(known) => Entry {
                title: seen.title,
                tags: seen.tags,
                author: known.author.or(seen.author),
                ..known
            },
            None => seen,
        })
    }

    fn app_name(&self, app_id: &str) -> Option<String> {
        let index = self.index.as_ref()?;
        index.app_name(app_id).map(str::to_string)
    }

    fn sorts(&self) -> Vec<Sort> {
        super::STEAM_SORTS.to_vec()
    }

    fn counts(&self, request: &Request) -> Option<Counts> {
        let index = self.index.as_ref()?;
        only_the_index_knows(request).then(|| index.counts(&request.query, &request.filters))
    }

    fn catalog(&self) -> Catalog {
        self.index
            .as_ref()
            .map_or_else(Catalog::default, |index| Catalog::of(index))
    }

    fn requires(&self, id: &str) -> Result<Vec<String>, Error> {
        let index = self.index.as_ref();
        Ok(index.map_or_else(Vec::new, |index| index.requires(id)))
    }

    fn needed_by(&self, id: &str) -> Result<Vec<String>, Error> {
        let index = self.index.as_ref();
        Ok(index.map_or_else(Vec::new, |index| index.needed_by(id)))
    }

    fn same_author(&self, id: &str) -> Result<Vec<String>, Error> {
        let index = self.index.as_ref();
        Ok(index.map_or_else(Vec::new, |index| index.same_author(id)))
    }

    fn collection_items(&self, ids: &[String]) -> Result<Vec<String>, Error> {
        workshop::expand_collections(ids)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rimworld::workshopsearch::{Filters, Query};
    use serde_json::json;

    /// `total` mods, numbered from 1, thirty to a page.
    struct Shelf {
        total: usize,
        asked: Mutex<Vec<Asked>>,
    }

    fn page_of(total: usize, ids: std::ops::Range<usize>) -> String {
        let results: Vec<Value> = ids
            .map(|id| {
                json!({
                    "publishedfileid": id.to_string(), "title": format!("Mod {id}"),
                    "creator": "7", "consumer_appid": APP_ID,
                    "tags": [{"tag": "Mod"}, {"tag": "1.7"}],
                })
            })
            .collect();
        let queries = json!({"queries": [
            {"queryKey": ["app_admin_access", APP_ID], "state": {"data": false}},
            {"queryKey": ["workshop_browse", {}], "state": {"data": {
                "total_count": total, "results": results,
                "creator_player_link_details":
                    [{"public_data": {"steamid": "7", "persona_name": "Ann"}}],
            }}},
        ]});
        let data = json!({"renderContext": {"queryData": queries.to_string()}});
        format!(
            "<html><script type=\"application/json\" id=\"valve-ssr-data\" nonce=\"x\">{data}</script></html>"
        )
    }

    impl Pages for Shelf {
        fn page(&self, asked: &Asked) -> Result<String, Error> {
            self.asked.lock().unwrap().push(asked.clone());
            let at: usize = asked.last().unwrap().1.parse().unwrap();
            let first = (at - 1) * PER_PAGE + 1;
            let last = (first + PER_PAGE).min(self.total + 1);
            Ok(page_of(self.total, first.min(last)..last))
        }

        fn details(&self, ids: &[String]) -> Result<Vec<Details>, Error> {
            let file = |id: &String| json!({"publishedfileid": id, "title": "By link"});
            let files = ids.iter().filter(|id| *id != "404").map(file);
            Ok(files.filter_map(|f| workshop::details_of(&f)).collect())
        }
    }

    fn shelf(total: usize) -> Arc<Shelf> {
        Arc::new(Shelf {
            total,
            asked: Mutex::default(),
        })
    }

    fn index() -> Arc<Index> {
        Arc::new(Index::new(vec![Entry {
            id: "2".into(),
            title: "Old name".into(),
            author: Some("Ann of old".into()),
            package_id: Some("ann.two".into()),
            tags: vec!["Mod".into(), "1.6".into()],
            requires: vec!["1".into()],
            dlc: vec!["1149640".into()],
        }]))
    }

    fn request(text: &str, offset: usize, count: usize) -> Request {
        Request {
            query: Query::parse(text),
            offset,
            count,
            ..Request::default()
        }
    }

    #[test]
    fn as_many_pages_are_asked_for_as_the_rows_wanted_take() {
        let pages = shelf(70);
        let site = Site::new(pages.clone(), None);
        let first = site.search(&request("roads", 0, 30)).unwrap();
        assert_eq!((first.ids.len(), first.total), (30, 70));
        assert_eq!(pages.asked.lock().unwrap().len(), 1);
        let across = site.search(&request("roads", 25, 10)).unwrap();
        assert_eq!(across.ids.first().unwrap(), "26");
        assert_eq!(across.ids.last().unwrap(), "35");
        let whole = site.search(&request("roads", 0, 300)).unwrap();
        assert_eq!(whole.ids.len(), 70);
        assert_eq!(pages.asked.lock().unwrap().len(), 1 + 2 + 3);
    }

    #[test]
    fn words_tags_and_the_sort_go_in_the_address() {
        let mut asked = request("rim roads @ann", 0, 30);
        asked.query.authors = vec!["ann".into()];
        asked.query.words = vec!["rim".into(), "roads".into()];
        asked.sort = Sort::Trending { days: 7 };
        asked.filters = Filters {
            include_tags: vec!["mod".into()],
            exclude_tags: vec!["1.5".into()],
            ..Filters::default()
        };
        let address = asked_of(&asked);
        for pair in [
            ("searchtext", "rim roads ann"),
            ("browsesort", "trend"),
            ("days", "7"),
            ("requiredtags[]", "Mod"),
            ("excludedtags[]", "1.5"),
        ] {
            assert!(
                address.iter().any(|(n, v)| (*n, v.as_str()) == pair),
                "{pair:?} in {address:?}"
            );
        }
    }

    #[test]
    fn a_mod_the_index_lacks_is_known_once_seen_and_one_it_has_keeps_what_only_it_knows() {
        let site = Site::new(shelf(3), Some(index()));
        assert!(site.entry("3").is_none());
        site.search(&request("", 0, 30)).unwrap();
        let new = site.entry("3").unwrap();
        assert_eq!(new.author.as_deref(), Some("Ann"));
        let both = site.entry("2").unwrap();
        assert_eq!((both.title.as_str(), both.tags.len()), ("Mod 2", 2));
        assert!(both.tags.contains(&"1.7".to_string()));
        assert_eq!(both.author.as_deref(), Some("Ann of old"));
        assert_eq!(both.package_id.as_deref(), Some("ann.two"));
        assert_eq!(both.requires, ["1"]);
    }

    #[test]
    fn what_only_the_index_knows_is_asked_of_it_alone() {
        let pages = shelf(3);
        let site = Site::new(pages.clone(), Some(index()));
        let mut asked = request("", 0, 30);
        assert!(site.counts(&asked).is_none());
        asked.filters.include_dlc = vec!["1149640".into()];
        assert_eq!(site.search(&asked).unwrap().ids, ["2"]);
        assert!(site.counts(&asked).is_some());
        assert!(pages.asked.lock().unwrap().is_empty());
    }

    #[test]
    fn a_package_id_steam_does_not_find_is_looked_up_in_the_index() {
        let site = Site::new(shelf(0), Some(index()));
        assert_eq!(site.search(&request("ann.two", 0, 30)).unwrap().ids, ["2"]);
    }

    #[test]
    fn mods_you_have_are_left_out_when_asked() {
        let site = Site::new(shelf(3), None);
        let mut asked = request("", 0, 30);
        asked.filters.installed = Some(vec!["2".into()]);
        assert_eq!(site.search(&asked).unwrap().ids, ["1", "3"]);
    }

    #[test]
    fn an_id_the_index_lacks_is_asked_of_steam() {
        let site = Site::new(shelf(0), Some(index()));
        let mut asked = request("", 0, 30);
        asked.query.ids = vec!["2".into(), "9".into(), "404".into()];
        assert_eq!(site.search(&asked).unwrap().ids, ["2", "9"]);
        assert_eq!(site.entry("9").unwrap().title, "By link");
    }

    #[test]
    fn a_page_without_the_results_is_a_failure_not_an_empty_search() {
        assert!(read("<html>Sorry</html>").is_err());
        assert!(read(&page_of(0, 1..1)).is_ok_and(|found| found.total == 0));
        let other = page_of(1, 1..2).replace("workshop_browse", "renamed");
        assert!(read(&other).is_err());
    }

    /// On the real page: `cargo test … steam_s_page_still -- --ignored`.
    #[test]
    #[ignore = "asks Steam"]
    fn steam_s_page_still_answers_as_read_here() {
        let site = Site::new(Arc::new(Online), None);
        let mut asked = request("harmony", 0, 60);
        asked.filters.include_tags = vec!["Mod".into(), "1.6".into()];
        let found = site.search(&asked).unwrap();
        assert_eq!(found.ids.len(), 60);
        assert_eq!(found.ids[0], "2009463077");
        let harmony = site.entry("2009463077").unwrap();
        assert!(harmony.author.is_some() && harmony.tags.contains(&"1.6".to_string()));
    }
}
