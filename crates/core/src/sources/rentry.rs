use crate::base::error::Error;
use crate::base::markup::unescaped;
use crate::mods::share::{self, Entry};
use crate::said;

const SITE: &str = "https://rentry.co";
const PAGE_LIMIT: u64 = 2_000_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Published {
    pub url: String,
    pub edit_code: String,
}

fn escaped(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        if matches!(c, '\\' | '`' | '*' | '_' | '[' | ']') {
            out.push('\\');
        }
        out.push(if c.is_control() { ' ' } else { c });
    }
    out
}

/// A space or a bracket would end a Markdown link early.
fn link_to(url: &str) -> Option<String> {
    let url = url.trim();
    let web = url.starts_with("https://") || url.starts_with("http://");
    web.then(|| {
        url.replace(' ', "%20")
            .replace('(', "%28")
            .replace(')', "%29")
    })
}

/// The list as a Markdown page. RimSort reads a page by its `{packageid: x}` tokens and its
/// `?id=` links alone.
pub fn document(game_version: &str, mods: &[Entry]) -> String {
    let mut text = share::heading(game_version, mods.len());
    for (at, m) in mods.iter().enumerate() {
        let name = escaped(&m.name);
        let shown = match m.url.as_deref().and_then(link_to) {
            Some(url) => format!("[{name}]({url})"),
            None => name,
        };
        text += &format!("{}. {shown} {{packageid: {}}}\n", at + 1, m.package_id);
    }
    text
}

/// The page's name in a link to rentry.co over https, whatever follows it (`/edit`, `/raw`, a query).
pub fn link_id(text: &str) -> Option<String> {
    let rest = text.trim().strip_prefix("https://rentry.co/")?;
    let id = rest.split(['/', '?', '#']).next()?;
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
    (!id.is_empty() && id.chars().all(plain)).then(|| id.to_string())
}

/// Format: a `Set-Cookie` value is `name=value; attributes`.
pub fn csrf_token(set_cookies: &[&str]) -> Option<String> {
    set_cookies
        .iter()
        .filter_map(|cookie| cookie.split(';').next()?.trim().strip_prefix("csrftoken="))
        .find(|token| !token.is_empty())
        .map(String::from)
}

fn encoded(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(char::from(byte))
            }
            _ => out += &format!("%{byte:02X}"),
        }
    }
    out
}

pub fn form(token: &str, text: &str) -> String {
    format!(
        "csrfmiddlewaretoken={}&text={}",
        encoded(token),
        encoded(text)
    )
}

/// Format: `{"status": "200", "url": …, "edit_code": …}`; on failure the status is another
/// number and `content` or `errors` says why.
pub fn published_from(json: &str) -> Result<Published, Error> {
    let answer: serde_json::Value = serde_json::from_str(json)
        .map_err(|_| Error::network(said!("Invalid response from Rentry.co")))?;
    let text = |key: &str| answer[key].as_str().map(str::to_string);
    let status = text("status").or_else(|| answer["status"].as_i64().map(|n| n.to_string()));
    if status.as_deref() == Some("200")
        && let Some(url) = text("url")
    {
        return Ok(Published {
            url,
            edit_code: text("edit_code").unwrap_or_default(),
        });
    }
    let why = text("content")
        .or_else(|| text("errors"))
        .or_else(|| {
            answer["errors"].as_array().map(|all| {
                all.iter()
                    .filter_map(|e| e.as_str())
                    .collect::<Vec<_>>()
                    .join("; ")
            })
        })
        .filter(|why| !why.is_empty())
        .unwrap_or_else(|| "no reason given".to_string());
    Err(Error::network(said!(
        "Rentry.co rejected the request ({})",
        why
    )))
}

/// Format: the edit page holds the text in its one `<textarea>`.
pub fn text_of_edit_page(page: &str) -> Option<String> {
    let at = page.find("<textarea")?;
    let after = &page[at..];
    let body = &after[after.find('>')? + 1..];
    let text = &body[..body.find("</textarea>")?];
    Some(unescaped(text.strip_prefix('\n').unwrap_or(text)).into_owned())
}

/// Blocks on the network.
pub fn publish(page: &str) -> Result<Published, Error> {
    let agent = crate::base::web::agent(crate::base::web::ANSWER);
    let home = agent
        .get(SITE)
        .call()
        .map_err(|_| Error::network(said!("Rentry.co could not be reached")))?;
    let cookies: Vec<&str> = home
        .headers()
        .get_all("set-cookie")
        .iter()
        .filter_map(|value| value.to_str().ok())
        .collect();
    let token = csrf_token(&cookies)
        .ok_or_else(|| Error::network(said!("Missing publishing token from Rentry.co")))?;
    let mut answer = match agent
        .post(format!("{SITE}/api/new"))
        .header("Referer", SITE)
        .header("Cookie", format!("csrftoken={token}"))
        .header("Content-Type", "application/x-www-form-urlencoded")
        .send(form(&token, page))
    {
        Ok(answer) => answer,
        Err(ureq::Error::StatusCode(code)) => {
            return Err(Error::network(said!("Rentry.co answered {}", code)));
        }
        Err(_) => return Err(Error::network(said!("Rentry.co could not be reached"))),
    };
    let body =
        crate::base::web::read_text(&mut answer, PAGE_LIMIT).map_err(crate::base::web::failed)?;
    published_from(&body)
}

/// The text of the page named `id`. Blocks on the network.
pub fn fetch(id: &str) -> Result<String, Error> {
    let mut answer = match crate::base::web::agent(crate::base::web::ANSWER)
        .get(format!("{SITE}/{id}/edit"))
        .call()
    {
        Ok(answer) => answer,
        Err(ureq::Error::StatusCode(404)) => {
            return Err(Error::network(said!(
                "There is no Rentry.co page at that link"
            )));
        }
        Err(ureq::Error::StatusCode(code)) => {
            return Err(Error::network(said!("Rentry.co answered {}", code)));
        }
        Err(_) => return Err(Error::network(said!("Rentry.co could not be reached"))),
    };
    let page =
        crate::base::web::read_text(&mut answer, PAGE_LIMIT).map_err(crate::base::web::failed)?;
    text_of_edit_page(&page)
        .ok_or_else(|| Error::network(said!("No readable text on this Rentry.co page")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, id: &str, url: Option<&str>) -> Entry {
        Entry {
            name: name.into(),
            package_id: id.into(),
            url: url.map(String::from),
        }
    }

    #[test]
    fn only_a_https_link_to_rentry_co_is_a_page() {
        assert_eq!(
            link_id(" https://rentry.co/abc-12/ \n").as_deref(),
            Some("abc-12")
        );
        assert_eq!(
            link_id("https://rentry.co/abc/edit?x=1").as_deref(),
            Some("abc")
        );
        for no in [
            "http://rentry.co/abc",
            "https://rentry.org/abc",
            "https://rentry.co.evil.com/abc",
            "https://rentry.co@evil.com/abc",
            "https://rentry.co/",
            "https://www.rentry.co/abc",
            "ludeon.rimworld",
        ] {
            assert_eq!(link_id(no), None, "{no}");
        }
    }

    #[test]
    fn the_token_comes_from_the_cookie_that_names_it() {
        let cookies = [
            "sessionid=x; Path=/",
            "csrftoken=tok123; expires=Fri; Path=/; SameSite=Lax",
        ];
        assert_eq!(csrf_token(&cookies).as_deref(), Some("tok123"));
        assert_eq!(csrf_token(&["sessionid=x"]), None);
        assert_eq!(csrf_token(&[]), None);
    }

    #[test]
    fn the_form_is_percent_encoded() {
        assert_eq!(
            form("t k", "A [b.c]\n&"),
            "csrfmiddlewaretoken=t%20k&text=A%20%5Bb.c%5D%0A%26"
        );
    }

    #[test]
    fn an_answer_gives_the_link_or_the_reason() {
        let ok = r#"{"status":"200","url":"https://rentry.co/xyz","edit_code":"e1"}"#;
        assert_eq!(
            published_from(ok).unwrap(),
            Published {
                url: "https://rentry.co/xyz".into(),
                edit_code: "e1".into()
            }
        );
        let refused = r#"{"status":"400","content":"Text is too long"}"#;
        assert!(
            published_from(refused)
                .unwrap_err()
                .to_string()
                .contains("Text is too long")
        );
        let listed = r#"{"status":"400","errors":["a","b"]}"#;
        assert!(
            published_from(listed)
                .unwrap_err()
                .to_string()
                .contains("a; b")
        );
        assert!(published_from("<html>").is_err());
    }

    #[test]
    fn the_text_is_read_out_of_the_edit_page() {
        let page = "<form><textarea name=\"text\" rows=3>\nA &lt;b&gt; &amp;amp; [x.y]\nz.w\n</textarea></form>";
        assert_eq!(
            text_of_edit_page(page).as_deref(),
            Some("A <b> &amp; [x.y]\nz.w\n")
        );
        assert_eq!(text_of_edit_page("<p>none</p>"), None);
    }

    #[test]
    fn the_uploaded_page_is_read_by_rimsort_and_by_rimstack() {
        let page = document(
            "1.6.4871 rev598",
            &[
                entry(
                    "Harmony",
                    "brrainz.harmony",
                    Some("https://steamcommunity.com/sharedfiles/filedetails/?id=2009463077"),
                ),
                entry("RimWorld", "ludeon.rimworld", None),
            ],
        );
        assert_eq!(
            page,
            "Created with RimStack\n\
             RimWorld game version this list was created for: 1.6.4871 rev598\n\
             Total # of mods: 2\n\n\
             1. [Harmony](https://steamcommunity.com/sharedfiles/filedetails/?id=2009463077) {packageid: brrainz.harmony}\n\
             2. RimWorld {packageid: ludeon.rimworld}\n"
        );
        assert_eq!(share::ids_in(&page), ["brrainz.harmony", "ludeon.rimworld"]);
    }

    #[test]
    fn a_name_or_an_address_cannot_break_its_link() {
        let line = |name: &str, url: &str| {
            let page = document("1.6", &[entry(name, "a.b_c", Some(url))]);
            assert_eq!(share::ids_in(&page), ["a.b_c"]);
            page.lines().last().unwrap().to_string()
        };
        assert_eq!(
            line("[CF] My_Mod*\n2", "https://x.y/a (b)"),
            r"1. [\[CF\] My\_Mod\* 2](https://x.y/a%20%28b%29) {packageid: a.b_c}"
        );
        for no_page in ["", "None", "javascript:alert(1)"] {
            assert_eq!(line("Mod", no_page), "1. Mod {packageid: a.b_c}");
        }
    }
}
