use std::sync::LazyLock;

use encoding_rs::GBK;
use regex_lite::Regex;
use scraper::{Html, Selector};
use url::Url;

static ARTICLE_PATH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^/(?:ys|dsj|dmq)/\d{8}/\d+\.htm$").unwrap());
static DATE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"20\d{2}-\d{2}-\d{2}").unwrap());
static EPISODE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?:S(\d{1,2})\s*E(\d{1,3})(?:\s*[-–~]\s*(?:S\d{1,2}\s*)?E?(\d{1,3}))?|第\s*(\d{1,2})\s*季[^\d]{0,8}(\d{1,3})\s*[-–~至]\s*(\d{1,3})\s*集|集数[：:]\s*(\d{1,3}))",
    )
    .unwrap()
});
static BTIH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)xt=urn:btih:([0-9a-f]{40})").unwrap());

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Detail {
    pub id: String,
    pub title: String,
    /// RFC 3339 时间戳，站点本地时间按 +08:00 处理
    pub date: Option<String>,
    pub episode: String,
    pub resolution: Option<String>,
    pub subtitle: Option<String>,
    pub magnets: Vec<String>,
}

/// 电影港页面声明 gb2312，GBK 是其超集。少数页面若声明 UTF-8 则按 UTF-8 读。
pub fn decode_html(body: &[u8]) -> String {
    let head_len = body.len().min(2048);
    let head = String::from_utf8_lossy(&body[..head_len]).to_ascii_lowercase();
    if head.contains("charset=utf-8") {
        return String::from_utf8_lossy(body).into_owned();
    }
    GBK.decode(body).0.into_owned()
}

fn percent_encode_bytes(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// 帝国 CMS 的搜索表单按页面字符集（GBK）提交；用 UTF-8 编码中文会得到 searchid=0。
pub fn search_form(keyword: &str) -> String {
    let (kb, _, _) = GBK.encode(keyword);
    let (submit, _, _) = GBK.encode("搜索");
    format!(
        "tempid=1&tbname=article&keyboard={}&show=title%2Csmalltext&Submit={}",
        percent_encode_bytes(&kb),
        percent_encode_bytes(&submit)
    )
}

pub fn detail_links(body: &[u8]) -> Vec<String> {
    let html = decode_html(body);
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
        if url.host_str() == Some("www.dygangs.me") && ARTICLE_PATH.is_match(url.path()) {
            let link = url.to_string();
            if !out.contains(&link) {
                out.push(link);
            }
        }
    }
    out
}

fn text(doc: &Html, selector: &str) -> String {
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

fn title_text(doc: &Html) -> String {
    let Ok(sel) = Selector::parse(".title") else {
        return String::new();
    };
    let raw: String = doc.select(&sel).take(1).flat_map(|n| n.text()).collect();
    raw.trim()
        .trim_matches(|c: char| c == '【' || c == '】' || c.is_whitespace())
        .trim()
        .to_string()
}

fn first_date(s: &str) -> Option<String> {
    DATE.find(s)
        .map(|m| format!("{}T00:00:00+08:00", m.as_str()))
}

fn episode_label(s: &str) -> String {
    let Some(c) = EPISODE.captures(s) else {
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

/// 从磁力链提取 40 位 info hash，供宿主按 info_hash 去重。
pub fn info_hash(magnet: &str) -> Option<String> {
    BTIH.captures(magnet)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_ascii_lowercase())
}

pub fn detail(body: &[u8], url: &str) -> Option<Detail> {
    let html = decode_html(body);
    let doc = Html::parse_document(&html);
    let title = title_text(&doc);
    if title.is_empty() {
        return None;
    }
    let content = text(&doc, "#dede_content");
    let mut magnets = Vec::new();
    let sel = Selector::parse("a[href^=\"magnet:\"]").unwrap();
    for a in doc.select(&sel) {
        if let Some(href) = a.value().attr("href")
            && href.len() < 8192
            && !magnets.contains(&href.to_owned())
        {
            magnets.push(href.to_owned());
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
                .map(|d| format!("【{}】", &d[..10]))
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

    fn gbk(s: &str) -> Vec<u8> {
        GBK.encode(s).0.into_owned()
    }

    #[test]
    fn form_is_gbk_encoded() {
        assert_eq!(
            search_form("凡人修仙传"),
            "tempid=1&tbname=article&keyboard=%B7%B2%C8%CB%D0%DE%CF%C9%B4%AB&show=title%2Csmalltext&Submit=%CB%D1%CB%F7"
        );
    }

    #[test]
    fn gbk_page_is_decoded() {
        let body =
            gbk("<meta charset=gb2312><div class=\"title\">【凡人修仙传 真人版[全集]】</div>");
        assert!(decode_html(&body).contains("凡人修仙传 真人版[全集]"));
    }

    #[test]
    fn detail_links_only_articles() {
        let body = gbk(r#"<a href="/ys/">电影</a>
               <a href="/dsj/20250728/57617.htm">凡人修仙传</a>
               <a href="/dsj/20250728/57617.htm">重复</a>
               <a href="https://www.dygangs.me/dmq/20200727/45148.htm">动漫</a>
               <a href="/e/search/result/?searchid=603865">搜索</a>"#);
        assert_eq!(
            detail_links(&body),
            vec![
                "https://www.dygangs.me/dsj/20250728/57617.htm",
                "https://www.dygangs.me/dmq/20200727/45148.htm",
            ]
        );
    }

    #[test]
    fn detail_parses_gbk_page() {
        let html = r#"<meta http-equiv="Content-Type" content="text/html; charset=gb2312">
            <div align="center" class="title">【凡人修仙传 真人版[全集]】</div>
            <table><tr><td id="dede_content">◎上映日期　2025-07-27(中国大陆)<br />◎集　　数　30<br />1080P 中字<br />
            <a href="magnet:?xt=urn:btih:19191ad2848a36f50e47dce6413ea622f1f6287a&amp;dn=%E5%87%A1%E4%BA%BA">磁力</a></td></tr></table>"#;
        let d = detail(&gbk(html), "https://www.dygangs.me/dsj/20250728/57617.htm").unwrap();
        assert_eq!(
            d.title,
            "【1080P】【集数未标注】【2025-07-27】凡人修仙传 真人版[全集]"
        );
        assert_eq!(d.date.as_deref(), Some("2025-07-27T00:00:00+08:00"));
        assert_eq!(d.resolution.as_deref(), Some("1080P"));
        assert_eq!(d.subtitle.as_deref(), Some("中字"));
        assert_eq!(d.magnets.len(), 1);
        assert!(d.magnets[0].contains("&dn="));
        assert_eq!(
            info_hash(&d.magnets[0]).as_deref(),
            Some("19191ad2848a36f50e47dce6413ea622f1f6287a")
        );
    }

    #[test]
    fn episode_is_prominent() {
        assert_eq!(episode_label("第1季 第1-15集"), "S01 E01–E15");
        assert_eq!(episode_label("S02E03"), "S02 E03");
        assert_eq!(episode_label("没有"), "集数未标注");
    }
}
