use std::collections::HashSet;

use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use scraper::{Html, Selector};
use url::Url;

const MAX_BODY: usize = 384 * 1024;
const MAX_RESULTS: usize = 20;

pub(crate) fn search_url(keyword: &str) -> Option<String> {
    let text = keyword.trim();
    if text.is_empty() || text.len() > 360 || matches!(text, "." | "..") {
        return None;
    }
    let part = utf8_percent_encode(text, NON_ALPHANUMERIC);
    Some(format!("https://sidhub.cc/s/{part}/"))
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Candidate {
    pub id: String,
    pub title: String,
    pub link: String,
    pub share_code: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum PageError {
    Blocked,
    Throttled,
    Http,
    Invalid,
    NoDirectLinks,
}

impl PageError {
    pub(crate) fn code(&self) -> &'static str {
        match self {
            Self::Blocked => "SIDHUB_ACCESS_BLOCKED",
            Self::Throttled => "SIDHUB_RATE_LIMITED",
            Self::Http => "SIDHUB_HTTP_ERROR",
            Self::Invalid => "SIDHUB_INVALID_PAGE",
            Self::NoDirectLinks => "SIDHUB_NO_DIRECT_LINKS",
        }
    }

    pub(crate) fn message(&self) -> &'static str {
        match self {
            Self::Blocked => "SidHub 拒绝程序访问或要求验证，请用浏览器手动选择并导入。",
            Self::Throttled => "SidHub 请求受限，请稍后手动重试。",
            Self::Http => "SidHub 搜索请求失败，未返回可读取的搜索页。",
            Self::Invalid => "SidHub 搜索页过大或不是有效的 UTF-8 页面。",
            Self::NoDirectLinks => "搜索页没有可识别的直链；可能没有结果，或链接需要在详情页查看。",
        }
    }
}

pub(crate) fn response_candidates(status: u16, body: &[u8]) -> Result<Vec<Candidate>, PageError> {
    match status {
        401 | 403 => return Err(PageError::Blocked),
        429 => return Err(PageError::Throttled),
        200 => {}
        _ => return Err(PageError::Http),
    }
    if body.len() > MAX_BODY {
        return Err(PageError::Invalid);
    }
    let html = std::str::from_utf8(body).map_err(|_| PageError::Invalid)?;
    let document = Html::parse_document(html);
    let title = Selector::parse("title").expect("static selector");
    if html.contains("/cdn-cgi/challenge-platform/")
        || document.select(&title).any(|node| {
            node.text()
                .collect::<String>()
                .trim()
                .eq_ignore_ascii_case("just a moment...")
        })
    {
        return Err(PageError::Blocked);
    }

    // Restrict the preview to links in semantic content blocks with a release title.
    let entries = Selector::parse("main article, [role=main] article").expect("static selector");
    let headings = Selector::parse("h2, h3, h4").expect("static selector");
    let anchors = Selector::parse("a[href]").expect("static selector");
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for entry in document.select(&entries) {
        let Some(heading) = entry.select(&headings).next() else {
            continue;
        };
        let title: String = heading.text().collect::<Vec<_>>().join(" ");
        let title: String = title.split_whitespace().collect::<Vec<_>>().join(" ");
        let title: String = title.chars().take(180).collect();
        if title.is_empty() {
            continue;
        }
        for anchor in entry.select(&anchors) {
            let Some((id, link, share_code)) = anchor.attr("href").and_then(resource_link) else {
                continue;
            };
            if seen.insert(id.clone()) {
                out.push(Candidate {
                    id,
                    title: title.clone(),
                    link,
                    share_code,
                });
            }
            if out.len() == MAX_RESULTS {
                return Ok(out);
            }
        }
    }
    if out.is_empty() {
        Err(PageError::NoDirectLinks)
    } else {
        Ok(out)
    }
}

fn resource_link(raw: &str) -> Option<(String, String, Option<String>)> {
    let raw = raw.trim();
    if raw.len() > 4096 || raw.chars().any(|ch| ch.is_control() || ch.is_whitespace()) {
        return None;
    }
    let url = Url::parse(raw).ok()?;
    match url.scheme() {
        "https"
            if matches!(
                url.host_str(),
                Some("115.com" | "www.115.com" | "115cdn.com")
            ) && url.username().is_empty()
                && url.password().is_none()
                && url.port().is_none() =>
        {
            let path = url.path().strip_prefix("/s/")?;
            let code = path.strip_suffix('/').unwrap_or(path);
            if code.is_empty()
                || code.len() > 64
                || !code.bytes().all(|ch| ch.is_ascii_alphanumeric())
            {
                return None;
            }
            let code = code.to_owned();
            Some((format!("115:{code}"), url.into(), Some(code)))
        }
        "magnet" if url.path().is_empty() && !url.has_authority() => {
            let hash = url.query_pairs().find_map(|(key, value)| {
                if key != "xt" {
                    return None;
                }
                let hash = value.strip_prefix("urn:btih:")?;
                if (hash.len() == 40 && hash.bytes().all(|ch| ch.is_ascii_hexdigit()))
                    || (hash.len() == 32
                        && hash
                            .bytes()
                            .all(|ch| matches!(ch.to_ascii_uppercase(), b'A'..=b'Z' | b'2'..=b'7')))
                {
                    Some(hash.to_ascii_lowercase())
                } else {
                    None
                }
            })?;
            Some((format!("bt:{hash}"), url.into(), None))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyword_is_only_one_path_segment() {
        assert_eq!(
            search_url(" 凡人/A?# ").as_deref(),
            Some("https://sidhub.cc/s/%E5%87%A1%E4%BA%BA%2FA%3F%23/")
        );
        assert!(search_url("..").is_none());
    }

    #[test]
    fn parses_only_safe_direct_links_in_fixture() {
        let html = include_bytes!("../tests/fixtures/search.html");
        let items = response_candidates(200, html).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].title, "虚构影片 · 4K");
        assert_eq!(items[0].share_code.as_deref(), Some("Example123"));
        assert!(items[0].link.ends_with("?password=demo"));
        assert!(items[1].id.starts_with("bt:"));
    }

    #[test]
    fn blocks_challenges_and_reports_unsupported_pages() {
        for (status, body, wanted) in [
            (403, "", PageError::Blocked),
            (429, "", PageError::Throttled),
            (200, "<title>Just a moment...</title>", PageError::Blocked),
            (
                200,
                "<main><article><h2>详情</h2></article></main>",
                PageError::NoDirectLinks,
            ),
        ] {
            let actual = response_candidates(status, body.as_bytes()).unwrap_err();
            assert_eq!(actual, wanted);
            assert!(!actual.code().is_empty());
            assert!(!actual.message().is_empty());
        }
    }
}
