//! The user manual as the app shows it: the contents read from mdBook's
//! `SUMMARY.md` (its `# Part` headings become the sidebar's groups), the
//! page order for Previous / Next, links inside a page resolved to another
//! page (and the heading it points at), a picture's path inside the manual,
//! a page split at its `##` headings (the "On this page" list and where a
//! link with `#anchor` scrolls to), and search over the pages' text.
//!
//! Paths are the manual's own, without `.md` and without a leading `./`
//! (`features/autotune`), always with `/`.

/// One page in the contents, `depth` 0 for a top-level entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManualEntry {
    pub title: String,
    pub path: String,
    pub depth: usize,
}

/// A group of the contents: a `# Part` of `SUMMARY.md`. The pages before the
/// first part and after the last `---` have no title.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManualGroup {
    pub title: Option<String>,
    pub entries: Vec<ManualEntry>,
}

/// Read mdBook's `SUMMARY.md`: `# Part` headings, `- [Title](./path.md)`
/// list items (two spaces per level), and bare `[Title](./path.md)` lines
/// before and after the parts. Empty groups are left out.
pub fn parse_summary(md: &str) -> Vec<ManualGroup> {
    let mut groups: Vec<ManualGroup> = vec![ManualGroup {
        title: None,
        entries: Vec::new(),
    }];
    for line in md.lines() {
        let trimmed = line.trim_start();
        if let Some(part) = line.strip_prefix("# ") {
            let part = part.trim();
            // The file's own "# Summary" title is not a part.
            if !part.eq_ignore_ascii_case("summary") {
                groups.push(ManualGroup {
                    title: Some(part.to_string()),
                    entries: Vec::new(),
                });
            }
            continue;
        }
        if trimmed == "---" {
            groups.push(ManualGroup {
                title: None,
                entries: Vec::new(),
            });
            continue;
        }
        let indent = line.len() - trimmed.len();
        let (item, depth) = match trimmed.strip_prefix("- ").or(trimmed.strip_prefix("* ")) {
            Some(rest) => (rest, indent / 2),
            None => (trimmed, 0),
        };
        let Some((title, target)) = link_parts(item) else {
            continue;
        };
        if target.is_empty() || is_web(target) {
            continue;
        }
        if let Some(group) = groups.last_mut() {
            group.entries.push(ManualEntry {
                title: title.to_string(),
                path: page_path(target),
                depth,
            });
        }
    }
    groups.retain(|g| !g.entries.is_empty());
    groups
}

/// `[title](target)` at the start of `s`.
fn link_parts(s: &str) -> Option<(&str, &str)> {
    let rest = s.strip_prefix('[')?;
    let close = rest.find("](")?;
    let target = &rest[close + 2..];
    let end = target.find(')')?;
    Some((&rest[..close], target[..end].trim()))
}

fn is_web(href: &str) -> bool {
    let lower = href.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:")
}

/// A target in `SUMMARY.md` as a manual path.
fn page_path(target: &str) -> String {
    let target = target.split('#').next().unwrap_or("");
    normalize(target.trim_start_matches("./"))
        .trim_end_matches(".md")
        .to_string()
}

/// `a/./b/../c` → `a/c`; leading `..` past the top are dropped.
fn normalize(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    parts.join("/")
}

/// The pages in reading order (for Previous / Next).
pub fn page_order(groups: &[ManualGroup]) -> Vec<&ManualEntry> {
    let mut seen = std::collections::HashSet::new();
    groups
        .iter()
        .flat_map(|g| g.entries.iter())
        .filter(|e| seen.insert(e.path.as_str()))
        .collect()
}

/// The pages either side of `path` in reading order.
pub fn neighbours<'a>(
    groups: &'a [ManualGroup],
    path: &str,
) -> (Option<&'a ManualEntry>, Option<&'a ManualEntry>) {
    let order = page_order(groups);
    match order.iter().position(|e| e.path == path) {
        Some(i) => (
            i.checked_sub(1).map(|p| order[p]),
            order.get(i + 1).copied(),
        ),
        None => (None, None),
    }
}

/// Where a link in a page goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManualLink {
    /// Another page (or the same), at a heading if `anchor` says.
    Page {
        path: String,
        anchor: Option<String>,
    },
    /// A web page or an email address, for the browser.
    Web(String),
}

/// Resolve `href` written in the page at `current`. `None` for what the
/// manual can't open (other schemes, empty links).
pub fn resolve_link(current: &str, href: &str) -> Option<ManualLink> {
    let href = href.trim();
    if href.is_empty() {
        return None;
    }
    if is_web(href) {
        return Some(ManualLink::Web(href.to_string()));
    }
    if href.contains(':') {
        return None;
    }
    let (file, anchor) = match href.split_once('#') {
        Some((f, a)) => (f, Some(a.to_string()).filter(|a| !a.is_empty())),
        None => (href, None),
    };
    let path = if file.is_empty() {
        current.to_string()
    } else {
        page_path(&relative_to(current, file))
    };
    Some(ManualLink::Page { path, anchor })
}

/// `href` written in the page at `current`, as a manual path (a picture's).
/// `None` for a web address.
pub fn resolve_file(current: &str, href: &str) -> Option<String> {
    let href = href.trim();
    if href.is_empty() || href.contains(':') {
        return None;
    }
    let href = href.split(['#', '?']).next().unwrap_or("");
    Some(normalize(&relative_to(current, href)))
}

fn relative_to(current: &str, href: &str) -> String {
    if let Some(abs) = href.strip_prefix('/') {
        return abs.trim_start_matches("manual/").to_string();
    }
    let dir = current.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
    if dir.is_empty() {
        href.to_string()
    } else {
        format!("{dir}/{href}")
    }
}

/// The anchor a heading gets, as mdBook makes it: lower case, letters,
/// digits, `-` and `_` kept, spaces to `-`, the rest dropped.
pub fn heading_anchor(text: &str) -> String {
    let mut out = String::new();
    for c in plain_heading(text).chars() {
        if c.is_alphanumeric() || c == '-' || c == '_' {
            out.extend(c.to_lowercase());
        } else if c == ' ' {
            out.push('-');
        }
    }
    out
}

/// A heading's text without Markdown marks (`**`, `` ` ``, links).
fn plain_heading(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text.trim();
    while let Some(c) = rest.chars().next() {
        if c == '[' {
            if let Some((title, _)) = link_parts(rest) {
                out.push_str(title);
                let skip = rest.find(')').map(|i| i + 1).unwrap_or(rest.len());
                rest = &rest[skip..];
                continue;
            }
        }
        if !matches!(c, '*' | '`' | '_') || c == '_' && out.ends_with(char::is_alphanumeric) {
            out.push(c);
        }
        rest = &rest[c.len_utf8()..];
    }
    out.trim().to_string()
}

/// A page cut at its `##` headings: the part before the first (its title
/// and introduction) and each section with its heading.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManualSection {
    /// The `##` heading's text (plain), `None` for the part before.
    pub heading: Option<String>,
    pub anchor: String,
    /// The Markdown of the section, its heading line included.
    pub markdown: String,
    /// The anchors of the `###` and deeper headings inside it.
    pub inner_anchors: Vec<String>,
}

/// Cut `md` at its `##` headings (not inside code blocks). The part before
/// the first is kept when it has anything in it.
pub fn page_sections(md: &str) -> Vec<ManualSection> {
    let mut out: Vec<ManualSection> = Vec::new();
    let mut current = ManualSection {
        heading: None,
        anchor: String::new(),
        markdown: String::new(),
        inner_anchors: Vec::new(),
    };
    let mut fence: Option<&str> = None;
    for line in md.lines() {
        let trimmed = line.trim_start();
        if let Some(f) = fence {
            if trimmed.starts_with(f) {
                fence = None;
            }
        } else if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fence = Some(&trimmed[..3]);
        } else if let Some(h) = line.strip_prefix("## ") {
            if !current.markdown.trim().is_empty() || current.heading.is_some() {
                out.push(current);
            }
            current = ManualSection {
                heading: Some(plain_heading(h)),
                anchor: heading_anchor(h),
                markdown: String::new(),
                inner_anchors: Vec::new(),
            };
        } else if line.starts_with("###") {
            let h = line.trim_start_matches('#');
            if h.starts_with(' ') {
                current.inner_anchors.push(heading_anchor(h));
            }
        } else if let Some(h) = line.strip_prefix("# ") {
            current.inner_anchors.push(heading_anchor(h));
        }
        current.markdown.push_str(line);
        current.markdown.push('\n');
    }
    if !current.markdown.trim().is_empty() {
        out.push(current);
    }
    out
}

/// Which section of `sections` holds `anchor` (its own heading or one
/// inside it).
pub fn section_of(sections: &[ManualSection], anchor: &str) -> Option<usize> {
    let anchor = anchor.to_lowercase();
    sections
        .iter()
        .position(|s| s.anchor == anchor || s.inner_anchors.contains(&anchor))
}

/// A page found by [`search_manual`]: where, its title, and a line of its
/// text around the first match (empty when only the title matched).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManualHit {
    pub path: String,
    pub title: String,
    pub snippet: String,
}

/// Pages whose title or text has every word of `query` (any case): title
/// matches first, then in reading order. `pages` are (path, title, text).
pub fn search_manual(
    pages: &[(String, String, String)],
    query: &str,
    most: usize,
) -> Vec<ManualHit> {
    let words: Vec<String> = query.split_whitespace().map(|w| w.to_lowercase()).collect();
    if words.is_empty() {
        return Vec::new();
    }
    let mut hits: Vec<(bool, ManualHit)> = Vec::new();
    for (path, title, text) in pages {
        let (lt, lx) = (title.to_lowercase(), text.to_lowercase());
        if !words.iter().all(|w| lt.contains(w) || lx.contains(w)) {
            continue;
        }
        let in_title = words.iter().all(|w| lt.contains(w));
        let snippet = words
            .iter()
            .find_map(|w| {
                text.lines().find(|l| {
                    l.to_lowercase().contains(w.as_str()) && !l.trim_start().starts_with('#')
                })
            })
            .map(snippet_line)
            .unwrap_or_default();
        hits.push((
            in_title,
            ManualHit {
                path: path.clone(),
                title: title.clone(),
                snippet,
            },
        ));
    }
    // Stable: reading order within each kind.
    hits.sort_by_key(|(t, _)| !*t);
    hits.into_iter().take(most).map(|(_, h)| h).collect()
}

/// A line of Markdown as plain text, cut to about 140 characters.
fn snippet_line(line: &str) -> String {
    let mut line = line.trim().trim_start_matches(['-', '*', '>', '|', ' ']);
    // A numbered item's "4. " and a task's "[ ] " / "[x] ".
    if let Some((n, rest)) = line.split_once(". ") {
        if !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) {
            line = rest;
        }
    }
    for task in ["[ ] ", "[x] ", "[X] "] {
        line = line.strip_prefix(task).unwrap_or(line);
    }
    let plain: String = line.chars().filter(|c| !matches!(c, '*' | '`')).collect();
    let mut out: String = plain.chars().take(140).collect();
    if plain.chars().count() > 140 {
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{
        heading_anchor, neighbours, page_order, page_sections, parse_summary, resolve_file,
        resolve_link, search_manual, section_of, ManualLink,
    };

    const SUMMARY: &str = "# Summary\n\n[Introduction](./introduction.md)\n\n# Getting Started\n\n- [Installation](./getting-started/installation.md)\n\n# Core Features\n\n- [Table Editing](./features/table-editing.md)\n  - [2D Tables](./features/table-editing/2d-tables.md)\n- [AutoTune](./features/autotune.md)\n- [Home](https://example.com)\n\n---\n\n[Changelog](./changelog.md)\n";

    #[test]
    fn the_summary_gives_groups_levels_and_order() {
        let groups = parse_summary(SUMMARY);
        let titles: Vec<_> = groups.iter().map(|g| g.title.as_deref()).collect();
        assert_eq!(
            titles,
            [None, Some("Getting Started"), Some("Core Features"), None]
        );
        let core = &groups[2].entries;
        assert_eq!(core.len(), 3, "the web link is left out");
        assert_eq!(core[1].path, "features/table-editing/2d-tables");
        assert_eq!(core[1].depth, 1);
        let order: Vec<_> = page_order(&groups)
            .iter()
            .map(|e| e.path.as_str())
            .collect();
        assert_eq!(order.first(), Some(&"introduction"));
        assert_eq!(order.last(), Some(&"changelog"));
        let (prev, next) = neighbours(&groups, "features/table-editing");
        assert_eq!(prev.unwrap().path, "getting-started/installation");
        assert_eq!(next.unwrap().path, "features/table-editing/2d-tables");
        assert_eq!(neighbours(&groups, "introduction").0, None);
    }

    #[test]
    fn links_resolve_against_the_page_they_are_in() {
        let at = "features/autotune/usage-guide";
        assert_eq!(
            resolve_link(at, "../../reference/troubleshooting.md#no-data"),
            Some(ManualLink::Page {
                path: "reference/troubleshooting".into(),
                anchor: Some("no-data".into())
            })
        );
        assert_eq!(
            resolve_link(at, "./filters.md"),
            Some(ManualLink::Page {
                path: "features/autotune/filters".into(),
                anchor: None
            })
        );
        assert_eq!(
            resolve_link(at, "#steps"),
            Some(ManualLink::Page {
                path: at.into(),
                anchor: Some("steps".into())
            })
        );
        assert_eq!(
            resolve_link("faq", "https://github.com/x"),
            Some(ManualLink::Web("https://github.com/x".into()))
        );
        assert_eq!(resolve_link("faq", "javascript:alert(1)"), None);
        assert_eq!(
            resolve_file(
                "features/table-editing/2d-tables",
                "../../screenshots/a.png"
            ),
            Some("screenshots/a.png".into())
        );
        assert_eq!(resolve_file("faq", "https://x/a.png"), None);
    }

    #[test]
    fn a_page_is_cut_at_its_second_level_headings() {
        let md = "# AutoTune\n\nIntro.\n\n## Before you start\n\nText.\n\n```\n## not a heading\n```\n\n### Lock cells\n\n## While **driving**\n\nMore.\n";
        let s = page_sections(md);
        assert_eq!(s.len(), 3);
        assert_eq!(s[0].heading, None);
        assert_eq!(s[1].heading.as_deref(), Some("Before you start"));
        assert!(s[1].markdown.contains("## not a heading"));
        assert_eq!(s[2].heading.as_deref(), Some("While driving"));
        assert_eq!(s[2].anchor, "while-driving");
        assert_eq!(section_of(&s, "lock-cells"), Some(1));
        assert_eq!(section_of(&s, "autotune"), Some(0));
        assert_eq!(
            heading_anchor("Using `rpm` & MAP (kPa)"),
            "using-rpm--map-kpa"
        );
        assert_eq!(heading_anchor("lambda_error"), "lambda_error");
    }

    #[test]
    fn search_puts_title_matches_first_and_quotes_the_line() {
        let pages = vec![
            (
                "a".to_string(),
                "Data Logging".to_string(),
                "# Data Logging\nRecords **lambda** at 100 Hz.".to_string(),
            ),
            (
                "b".to_string(),
                "Lambda delay".to_string(),
                "# Lambda delay\nThe wideband lags.".to_string(),
            ),
        ];
        let hits = search_manual(&pages, "LAMBDA", 10);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].path, "b");
        assert_eq!(hits[1].snippet, "Records lambda at 100 Hz.");
        let tasks = vec![(
            "c".to_string(),
            "Setup".to_string(),
            "- [ ] Wideband fitted\n4. Check the wideband".to_string(),
        )];
        assert_eq!(
            search_manual(&tasks, "wideband", 1)[0].snippet,
            "Wideband fitted"
        );
        assert!(search_manual(&pages, "lambda nothing", 10).is_empty());
        assert!(search_manual(&pages, "  ", 10).is_empty());
    }
}
