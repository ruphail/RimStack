//! Markdown, as authors write a description for GitHub, said again in the BBCode the reader
//! takes: headings, lists, quotes, fenced code, rules, emphasis, links and pictures. What is
//! not Markdown, BBCode among it, is left as it was.

use super::{safe_link, within};

pub(super) fn to_bbcode(text: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut lists: Vec<(usize, bool)> = Vec::new();
    let (mut quote, mut fence) = (false, false);
    let close = |lines: &mut Vec<String>, tag: &str| match lines.last_mut() {
        Some(last) => *last += tag,
        None => lines.push(tag.to_string()),
    };
    let close_lists = |lines: &mut Vec<String>, lists: &mut Vec<(usize, bool)>, to: usize| {
        for (_, ordered) in lists.drain(to..).rev() {
            close(lines, if ordered { "[/olist]" } else { "[/list]" });
        }
    };
    for line in text.lines() {
        let trimmed = line.trim_start();
        if fence {
            match trimmed.starts_with("```") {
                true => {
                    close(&mut lines, "[/code]");
                    fence = false;
                }
                false => lines.push(line.to_string()),
            }
            continue;
        }
        let indent: usize = line[..line.len() - trimmed.len()]
            .chars()
            .map(|c| if c == '\t' { 4 } else { 1 })
            .sum();
        if quote && !trimmed.starts_with('>') {
            close(&mut lines, "[/quote]");
            quote = false;
        }
        if trimmed.starts_with("```") {
            close_lists(&mut lines, &mut lists, 0);
            lines.push("[code]".into());
            fence = true;
            continue;
        }
        if is_rule(trimmed) {
            close_lists(&mut lines, &mut lists, 0);
            lines.push("[hr][/hr]".into());
            continue;
        }
        if let Some((ordered, said)) = item(trimmed) {
            let kept = lists
                .iter()
                .take_while(|&&(at, kind)| at < indent || (at == indent && kind == ordered))
                .count();
            close_lists(&mut lines, &mut lists, kept);
            let mut opened = String::new();
            if lists.last().is_none_or(|&(at, _)| at < indent) {
                lists.push((indent, ordered));
                opened += if ordered { "[olist]" } else { "[list]" };
            }
            lines.push(format!("{opened}[*]{}", inline(said)));
            continue;
        }
        if !lists.is_empty() {
            match (trimmed.is_empty(), indent > 0) {
                (true, _) => {
                    lines.push(String::new());
                    continue;
                }
                (false, true) => {
                    if let Some(last) = lines.last_mut() {
                        *last += &format!(" {}", inline(trimmed));
                    }
                    continue;
                }
                (false, false) => close_lists(&mut lines, &mut lists, 0),
            }
        }
        if let Some(said) = trimmed.strip_prefix('>') {
            let said = inline(said.strip_prefix(' ').unwrap_or(said));
            match quote {
                true => lines.push(said),
                false => lines.push(format!("[quote]{said}")),
            }
            quote = true;
            continue;
        }
        match heading(trimmed) {
            Some((1, title)) => lines.push(format!("[h1]{}[/h1]", inline(title))),
            Some((_, title)) => lines.push(format!("[h2]{}[/h2]", inline(title))),
            None => lines.push(inline(line)),
        }
    }
    close_lists(&mut lines, &mut lists, 0);
    if quote {
        close(&mut lines, "[/quote]");
    }
    if fence {
        close(&mut lines, "[/code]");
    }
    lines.join("\n")
}

fn heading(line: &str) -> Option<(usize, &str)> {
    let level = line.bytes().take_while(|&b| b == b'#').count();
    let title = line[level..].strip_prefix(' ')?;
    (1..=6)
        .contains(&level)
        .then(|| (level, title.trim_end().trim_end_matches('#').trim_end()))
}

fn is_rule(line: &str) -> bool {
    let marks: String = line.chars().filter(|c| !c.is_whitespace()).collect();
    marks.len() >= 3
        && ["-", "*", "_"]
            .iter()
            .any(|mark| marks.chars().all(|c| c.to_string() == *mark))
}

/// Whether `line` is a list item, ordered or not, and its words.
fn item(line: &str) -> Option<(bool, &str)> {
    for mark in ["- ", "* ", "+ "] {
        if let Some(said) = line.strip_prefix(mark) {
            return Some((false, said));
        }
    }
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    let after = line.get(digits..)?;
    let said = after
        .strip_prefix(". ")
        .or_else(|| after.strip_prefix(") "))?;
    (1..=9).contains(&digits).then_some((true, said))
}

fn inline(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while let Some(c) = text[at..].chars().next() {
        let rest = &text[at..];
        let read = picture(rest)
            .or_else(|| badge(rest))
            .or_else(|| link(rest))
            .or_else(|| bracketed(rest))
            .or_else(|| code(rest))
            .or_else(|| emphasis(text, at));
        match read {
            Some((said, used)) => {
                out += &said;
                at += used;
            }
            None => {
                out.push(c);
                at += c.len_utf8();
            }
        }
    }
    out
}

/// `[words](address)`: the words and the address, and how far it reaches.
fn link_parts(rest: &str) -> Option<(&str, &str, usize)> {
    let inside = within(rest.strip_prefix('[')?);
    let close = inside.find("](")?;
    let words = &inside[..close];
    if words.contains(['[', ']', '\n']) {
        return None;
    }
    let after = &inside[close + 2..];
    let end = after.find(')')?;
    let address = after[..end].trim();
    (!address.contains(char::is_whitespace)).then_some((words, address, 1 + close + 2 + end + 1))
}

fn picture(rest: &str) -> Option<(String, usize)> {
    let (_, address, used) = link_parts(rest.strip_prefix('!')?)?;
    address
        .starts_with("https://")
        .then(|| (format!("[img]{address}[/img]"), used + 1))
}

/// `[![words](picture)](address)`, as a README's badges and screenshots are: the picture alone.
fn badge(rest: &str) -> Option<(String, usize)> {
    let inside = rest.strip_prefix('[')?;
    let (_, _, used) = link_parts(inside.strip_prefix('!')?)?;
    let after = within(inside[used + 1..].strip_prefix("](")?);
    let end = after.find(')')?;
    let shown = picture(inside).map_or_else(String::new, |(shown, _)| shown);
    Some((shown, 1 + used + 1 + 2 + end + 1))
}

fn link(rest: &str) -> Option<(String, usize)> {
    let (words, address, used) = link_parts(rest)?;
    safe_link(address).then(|| (format!("[url={address}]{}[/url]", inline(words)), used))
}

/// A BBCode tag, or other words in brackets, passed on as they are.
fn bracketed(rest: &str) -> Option<(String, usize)> {
    let inside = within(rest.strip_prefix('[')?);
    let close = inside.find(']')?;
    let tag = &inside[..close];
    let named = tag.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '/' || c == '*');
    (named && !tag.contains(['[', '\n'])).then(|| (rest[..close + 2].to_string(), close + 2))
}

fn code(rest: &str) -> Option<(String, usize)> {
    let inside = within(rest.strip_prefix('`')?);
    let close = inside.find('`').filter(|&close| close > 0)?;
    Some((inside[..close].to_string(), close + 2))
}

/// Emphasis opens where a word starts and closes where one ends, so `snake_case` and `5*3*2`
/// stay as they are; a mark after a backslash is a character, as `¯\_(ツ)_/¯` is.
fn emphasis(text: &str, at: usize) -> Option<(String, usize)> {
    let rest = &text[at..];
    let (mark, tag) = [
        ("**", "b"),
        ("__", "b"),
        ("~~", "strike"),
        ("*", "i"),
        ("_", "i"),
    ]
    .into_iter()
    .find(|(mark, _)| rest.starts_with(mark))?;
    let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    let before = text[..at].chars().next_back();
    if word(before) || before == Some('\\') {
        return None;
    }
    let inside = &rest[mark.len()..];
    if inside.starts_with(char::is_whitespace) || inside.starts_with(mark) {
        return None;
    }
    let searched = within(inside);
    let mut from = 0;
    while let Some(found) = searched[from..].find(mark).map(|f| f + from) {
        let before = inside[..found].chars().next_back();
        let after = inside[found + mark.len()..].chars().next();
        if found > 0 && before.is_some_and(|c| !c.is_whitespace()) && !word(after) {
            let said = format!("[{tag}]{}[/{tag}]", inline(&inside[..found]));
            return Some((said, mark.len() * 2 + found));
        }
        from = found + mark.len();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::super::{Block, Kind, Piece, blocks, pieces};

    fn kinds(text: &str) -> Vec<(Kind, String)> {
        blocks(text).iter().map(|b| (b.kind, b.text())).collect()
    }

    fn item(depth: usize, number: Option<usize>) -> Kind {
        Kind::Item { depth, number }
    }

    #[test]
    fn marks_that_never_close_are_read_in_a_time_that_grows_with_the_text() {
        let text = "[a *b `c _d <e ".repeat(20_000);
        let nested = format!("{}x{}", "*_".repeat(20_000), "_*".repeat(20_000));
        let started = std::time::Instant::now();
        assert!(!blocks(&text).is_empty());
        assert!(!blocks(&nested).is_empty());
        assert!(started.elapsed() < std::time::Duration::from_secs(2));
    }

    #[test]
    fn a_description_written_for_github_reads_as_titles_lists_and_paragraphs() {
        let text = "# Rimbody\n\n## Features\n* Gain muscle\n* Workout schedule\n\n## Description\nRimbody allows\nyour pawns.";
        assert_eq!(
            kinds(text),
            [
                (Kind::Heading(1), "Rimbody".into()),
                (Kind::Heading(2), "Features".into()),
                (item(1, None), "Gain muscle".into()),
                (item(1, None), "Workout schedule".into()),
                (Kind::Heading(2), "Description".into()),
                (Kind::Paragraph, "Rimbody allows\nyour pawns.".into()),
            ]
        );
    }

    #[test]
    fn emphasis_strikes_and_links_keep_their_words() {
        let read = blocks("**bold** and *slanted* ~~gone~~ [Harmony](https://h.org/a_b) `code`");
        let runs: Vec<(&str, bool, bool, bool, Option<&str>)> = read[0]
            .runs
            .iter()
            .map(|r| {
                (
                    r.text.as_str(),
                    r.bold,
                    r.italic,
                    r.strike,
                    r.link.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            runs,
            [
                ("bold", true, false, false, None),
                (" and ", false, false, false, None),
                ("slanted", false, true, false, None),
                (" ", false, false, false, None),
                ("gone", false, false, true, None),
                (" ", false, false, false, None),
                ("Harmony", false, false, false, Some("https://h.org/a_b")),
                (" code", false, false, false, None),
            ]
        );
    }

    #[test]
    fn numbered_items_count_and_an_indented_item_goes_deeper() {
        assert_eq!(
            kinds("1. One\n2. Two\n   - Inner\n     carried on\n3. Three"),
            [
                (item(1, Some(1)), "One".into()),
                (item(1, Some(2)), "Two".into()),
                (item(2, None), "Inner carried on".into()),
                (item(1, Some(3)), "Three".into()),
            ]
        );
    }

    #[test]
    fn quotes_code_and_rules_are_blocks_of_their_own() {
        assert_eq!(
            kinds("> Said\n> twice\n\n```\n# not a title\n**kept**\n```\n---\nEnd"),
            [
                (Kind::Quote, "Said\ntwice".into()),
                (Kind::Code, "# not a title\n**kept**".into()),
                (Kind::Rule, String::new()),
                (Kind::Paragraph, "End".into()),
            ]
        );
    }

    #[test]
    fn what_only_looks_like_markdown_stays_as_written() {
        let text = |t: &str| kinds(t).into_iter().map(|(_, t)| t).collect::<Vec<_>>();
        assert_eq!(
            text("snake_case_name and 5*3*2 and a * b"),
            ["snake_case_name and 5*3*2 and a * b"]
        );
        assert_eq!(
            text("see https://e.org/some_path_here #1 mod"),
            ["see https://e.org/some_path_here #1 mod"]
        );
        assert_eq!(text("[CF] Mod [1.6] (old)"), ["[CF] Mod [1.6] (old)"]);
        assert_eq!(text("A: ¯\\_(ツ)_/¯"), ["A: ¯\\_(ツ)_/¯"]);
        assert_eq!(
            text("[link](javascript:alert)"),
            ["[link](javascript:alert)"]
        );
        assert_eq!(
            kinds("[list][*]_One_[*]Two[/list]"),
            [(item(1, None), "One".into()), (item(1, None), "Two".into())]
        );
    }

    #[test]
    fn a_markdown_picture_is_a_picture() {
        let found = pieces("Intro\n![shot](https://a.example/1.png)\nEnd", 3);
        assert_eq!(found.len(), 3);
        assert_eq!(found[1], Piece::Image("https://a.example/1.png".into()));
        assert!(
            matches!(&found[2], Piece::Text(read) if read.iter().map(Block::text).collect::<String>() == "End")
        );
        let linked = pieces(
            "[![shot](https://a.example/2.png)](https://a.example/full)",
            3,
        );
        assert_eq!(linked, [Piece::Image("https://a.example/2.png".into())]);
    }
}
