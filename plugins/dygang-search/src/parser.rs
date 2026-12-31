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
/// 磁力文件名里的集数：S01E24 / 第24集 / 01-04 / 24 等（按优先级逐个匹配）。
static SEASON_EP: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)S(\d{1,2})\s*E(\d{1,3})(?:\s*[-–~]\s*(?:S\d{1,2}\s*)?E?(\d{1,3}))?").unwrap()
});
static CN_RANGE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"第?\s*(\d{1,3})\s*[-–~至]\s*(\d{1,3})\s*集").unwrap());
static CN_SINGLE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"第\s*(\d{1,3})\s*集|(\d{1,3})\s*集").unwrap());
static BARE_RANGE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(\d{1,3})\s*[-–~]\s*(\d{1,3})").unwrap());
static BARE_SINGLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\d{1,3})").unwrap());
/// 磁力文件名常见技术字段与年份，识别集数前先剔除，避免 2160p / 60fps / 2025 误判。
static TECH_TOKEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?:[.\s_-]?(?:19|20)\d{2}|[.\s_-]?(?:[247]160p|1080p|720p|480p|2160|1080|720|60fps|30fps|24fps|23\.976fps|x26[45]|h\.?26[45]|hevc|avc|web-?dl|bluray|bdrip|remux|aac|dts|flac|10bit|8bit|国粤双语|中英双字))+",
    )
    .unwrap()
});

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

/// 从磁力 `dn` 提取具体集数，返回 (展示标签, 起始集, 结束集)。
/// 电影或没有集数字样的资源返回 None，由调用方保持原顺序。
pub fn magnet_episode(magnet: &str) -> Option<(String, u32, u32)> {
    let url = Url::parse(magnet).ok()?;
    let dn = url
        .query_pairs()
        .find(|(k, _)| k.eq_ignore_ascii_case("dn"))
        .map(|(_, v)| v.into_owned())?;
    if dn.is_empty() {
        return None;
    }
    let clean = TECH_TOKEN.replace_all(&dn, " ");
    let num = |s: &str| s.parse::<u32>().ok();
    let label = |start: u32, end: u32, season: Option<u32>| -> String {
        match season {
            Some(s) if start == end => format!("S{s:0>2} E{start:0>2}"),
            Some(s) => format!("S{s:0>2} E{start:0>2}–E{end:0>2}"),
            None if start == end => format!("E{start:0>2}"),
            None => format!("E{start:0>2}–E{end:0>2}"),
        }
    };
    if let Some(c) = SEASON_EP.captures(&clean) {
        let season = num(c.get(1)?.as_str())?;
        let start = num(c.get(2)?.as_str())?;
        let end = c.get(3).and_then(|m| num(m.as_str())).unwrap_or(start);
        return Some((label(start, end, Some(season)), start, end));
    }
    if let Some(c) = CN_RANGE.captures(&clean) {
        let start = num(c.get(1)?.as_str())?;
        let end = num(c.get(2)?.as_str())?;
        return Some((label(start, end, None), start, end));
    }
    if let Some(c) = CN_SINGLE.captures(&clean) {
        let m = c.get(1).or_else(|| c.get(2))?;
        let n = num(m.as_str())?;
        return Some((label(n, n, None), n, n));
    }
    if let Some(c) = BARE_RANGE.captures(&clean) {
        let start = num(c.get(1)?.as_str())?;
        let end = num(c.get(2)?.as_str())?;
        if start <= 200 && end <= 200 {
            return Some((label(start, end, None), start, end));
        }
    }
    if let Some(c) = BARE_SINGLE.captures(&clean)
        && let Some(n) = num(c.get(1)?.as_str())
        && n <= 200
    {
        return Some((label(n, n, None), n, n));
    }
    None
}

/// 从磁力 `xl` 参数读取精确字节数（exact length）；站点未提供时返回 None。
pub fn magnet_size(magnet: &str) -> Option<u64> {
    let url = Url::parse(magnet).ok()?;
    let raw = url
        .query_pairs()
        .find(|(k, _)| k.eq_ignore_ascii_case("xl"))
        .map(|(_, v)| v.into_owned())?;
    let size = raw.parse::<u64>().ok()?;
    (size > 0 && size <= 100 * 1024_u64.pow(4)).then_some(size)
}

/// 集数信息：(展示标签, 起始集, 结束集)
pub type MagnetEpisode = (String, u32, u32);
pub type SortedMagnet = (String, Option<MagnetEpisode>);

/// 按磁力文件名里的集数倒序排列（最新集优先），无集数的排在后面并保持原顺序。
pub fn sort_magnets(magnets: &[String]) -> Vec<SortedMagnet> {
    let mut out: Vec<_> = magnets
        .iter()
        .map(|m| (m.clone(), magnet_episode(m)))
        .collect();
    out.sort_by(|a, b| {
        let ka = a.1.as_ref().map(|(_, start, end)| (*end, *start));
        let kb = b.1.as_ref().map(|(_, start, end)| (*end, *start));
        kb.cmp(&ka)
    });
    out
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

    fn magnet(name: &str) -> String {
        let pct = Url::parse_with_params(
            "magnet:?xt=urn:btih:0000000000000000000000000000000000000000",
            &[("dn", name)],
        )
        .unwrap();
        pct.into()
    }

    #[test]
    fn magnet_episode_parses_real_names() {
        let cases = [
            ("凡人修仙传01-04", Some(("E01–E04", 1, 4))),
            ("凡人修仙传01-04.2160p.60fps", Some(("E01–E04", 1, 4))),
            ("凡人修仙传25", Some(("E25", 25, 25))),
            ("凡人修仙传14-16.2160p.60fps", Some(("E14–E16", 14, 16))),
            ("某剧.S02E03.1080P", Some(("S02 E03", 3, 3))),
            ("某剧 第1-15集", Some(("E01–E15", 1, 15))),
            ("某电影.2025.1080P.中字", None),
        ];
        for (name, expected) in cases {
            let got = magnet_episode(&magnet(name));
            assert_eq!(
                got,
                expected.map(|(l, s, e)| (l.to_string(), s, e)),
                "{name}"
            );
        }
    }

    #[test]
    fn magnets_are_sorted_by_episode_desc() {
        let list: Vec<String> = [
            "凡人修仙传01-04",
            "凡人修仙传25",
            "凡人修仙传14-16.2160p.60fps",
            "凡人修仙传16",
            "凡人修仙传24",
        ]
        .iter()
        .map(|s| magnet(s))
        .collect();
        let labels: Vec<String> = sort_magnets(&list)
            .into_iter()
            .map(|(_, ep)| ep.map(|(label, _, _)| label).unwrap_or_default())
            .collect();
        assert_eq!(labels, ["E25", "E24", "E16", "E14–E16", "E01–E04"]);
    }

    #[test]
    fn magnet_size_reads_xl() {
        assert_eq!(
            magnet_size(
                "magnet:?xt=urn:btih:19191ad2848a36f50e47dce6413ea622f1f6287a&xl=2423969313&dn=%E7%94%B5%E5%BD%B1"
            ),
            Some(2_423_969_313)
        );
        assert_eq!(
            magnet_size("magnet:?xt=urn:btih:19191ad2848a36f50e47dce6413ea622f1f6287a&dn=abc"),
            None
        );
        assert_eq!(
            magnet_size("magnet:?xt=urn:btih:19191ad2848a36f50e47dce6413ea622f1f6287a&xl=0"),
            None
        );
        assert_eq!(
            magnet_size("magnet:?xt=urn:btih:19191ad2848a36f50e47dce6413ea622f1f6287a&xl=abc"),
            None
        );
    }

    #[test]
    fn movies_keep_original_order() {
        let list: Vec<String> = ["某电影.A.2025", "某电影.B.2024"]
            .iter()
            .map(|s| magnet(s))
            .collect();
        let sorted = sort_magnets(&list);
        assert_eq!(sorted[0].0, list[0]);
        assert_eq!(sorted[1].0, list[1]);
        assert!(sorted.iter().all(|(_, ep)| ep.is_none()));
    }
}
