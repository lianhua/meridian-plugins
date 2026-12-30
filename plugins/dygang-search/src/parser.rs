use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use scraper::{Html, Selector};
use url::Url;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Detail {
    pub id: String,
    pub title: String,
    pub date: Option<String>,
    pub episode: String,
    pub resolution: Option<String>,
    pub subtitle: Option<String>,
    pub magnets: Vec<String>,
}

pub fn search_form(keyword: &str) -> String {
    let enc = |s: &str| utf8_percent_encode(s, NON_ALPHANUMERIC).to_string();
    format!(
        "tempid=1&tbname=article&keyboard={}&show=title%2Csmalltext&Submit={}",
        enc(keyword),
        enc("搜索")
    )
}

pub fn detail_links(body: &[u8]) -> Vec<String> {
    let html = String::from_utf8_lossy(body);
    let doc = Html::parse_document(&html);
    let selector = Selector::parse("a[href]").unwrap();
    let mut out = Vec::new();
    for node in doc.select(&selector) {
        let Some(href) = node.value().attr("href") else {
            continue;
        };
        let Ok(url) = Url::parse("https://www.dygangs.me").and_then(|base| base.join(href)) else {
            continue;
        };
        if url.host_str() == Some("www.dygangs.me")
            && (url.path().starts_with("/ys/")
                || url.path().starts_with("/dsj/")
                || url.path().starts_with("/dmq/"))
            && !out.contains(&url.to_string())
        {
            out.push(url.to_string());
        }
    }
    out
}

fn text(doc: &scraper::Html, selector: &str) -> String {
    let Ok(sel) = Selector::parse(selector) else {
        return String::new();
    };
    doc.select(&sel)
        .flat_map(|n| n.text())
        .collect::<Vec<_>>()
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn first_date(s: &str) -> Option<String> {
    let re = regex_lite::Regex::new(r"20\d{2}-\d{2}-\d{2}").ok()?;
    re.find(s).map(|m| m.as_str().to_owned())
}

fn episode_label(s: &str) -> String {
    let re = regex_lite::Regex::new(r"(?i)(?:S(\d{1,2})\s*E(\d{1,3})(?:\s*[-–~]\s*(?:S\d{1,2}\s*)?E?(\d{1,3}))?|第\s*(\d{1,2})\s*季[^\d]{0,8}(\d{1,3})\s*[-–~至]\s*(\d{1,3})\s*集|集数[：:]\s*(\d{1,3}))").unwrap();
    let Some(c) = re.captures(s) else {
        return "集数未标注".into();
    };
    if let Some(season) = c.get(1) {
        let start = c.get(2).unwrap().as_str();
        let end = c.get(3).map(|m| m.as_str()).unwrap_or(start);
        return if start == end {
            format!("S{:0>2} E{:0>2}", season.as_str(), start)
        } else {
            format!("S{:0>2} E{:0>2}–E{:0>2}", season.as_str(), start, end)
        };
    }
    if let Some(season) = c.get(4) {
        return format!(
            "S{:0>2} E{:0>2}–E{:0>2}",
            season.as_str(),
            c.get(5).unwrap().as_str(),
            c.get(6).unwrap().as_str()
        );
    }
    format!("E{}", c.get(7).unwrap().as_str())
}

pub fn detail(body: &[u8], url: &str) -> Option<Detail> {
    let html = String::from_utf8_lossy(body);
    let doc = Html::parse_document(&html);
    let title = text(&doc, ".title");
    if title.is_empty() {
        return None;
    }
    let content = text(&doc, "#dede_content");
    let mut magnets = Vec::new();
    let sel = Selector::parse("a[href^=\"magnet:\"]").unwrap();
    for a in doc.select(&sel) {
        if let Some(href) = a.value().attr("href") {
            if href.len() < 8192 && !magnets.contains(&href.to_owned()) {
                magnets.push(href.to_owned());
            }
        }
    }
    if magnets.is_empty() {
        return None;
    }
    let resolution = [
        "8K", "4K", "2160P", "1080P", "720P", "BD", "WEB-DL", "REMUX",
    ]
    .iter()
    .find(|x| {
        content
            .to_ascii_uppercase()
            .contains(&x.to_ascii_uppercase())
    })
    .map(|x| x.to_string());
    let subtitle = [
        "简中",
        "简英",
        "中字",
        "双语",
        "内封",
        "外挂",
        "英语",
        "中文字幕",
    ]
    .iter()
    .find(|x| content.contains(**x))
    .map(|x| x.to_string());
    let date = first_date(&content);
    let episode = episode_label(&content);
    Some(Detail {
        id: url.to_owned(),
        title: format!(
            "【{}】【{}】{}{}",
            resolution.clone().unwrap_or_else(|| "分辨率未标注".into()),
            episode,
            date.as_deref()
                .map(|d| format!("【{d}】"))
                .unwrap_or_default(),
            title
        ),
        date,
        episode,
        resolution,
        subtitle,
        magnets,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn form_is_known() {
        assert!(search_form("洗净").contains("tempid=1"));
        assert!(search_form("洗净").contains("keyboard="));
    }
    #[test]
    fn episode_is_prominent() {
        assert_eq!(episode_label("第1季 第1-15集"), "S01 E01–E15");
        assert_eq!(episode_label("S02E03"), "S02 E03");
        assert_eq!(episode_label("没有"), "集数未标注");
    }
}
