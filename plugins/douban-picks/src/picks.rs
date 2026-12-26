//! 豆瓣 Frodo 接口的签名与榜单解析。纯逻辑，原生测试。
//! apiKey / secret 是豆瓣 App 的公开共享客户端常量，不是个人凭据。

use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashSet;

pub struct Category {
    pub id: &'static str,
    pub name: &'static str,
    pub collection: &'static str,
    pub kind: &'static str,
}

pub const CATEGORIES: &[Category] = &[
    Category {
        id: "hot",
        name: "实时热门电影",
        collection: "movie_real_time_hotest",
        kind: "movie",
    },
    Category {
        id: "hot-tv",
        name: "实时热剧",
        collection: "tv_real_time_hotest",
        kind: "tv",
    },
    Category {
        id: "recent-tv",
        name: "近期热剧",
        collection: "tv_hot",
        kind: "tv",
    },
    Category {
        id: "domestic",
        name: "国产新剧",
        collection: "tv_domestic",
        kind: "tv",
    },
    Category {
        id: "american",
        name: "美剧",
        collection: "tv_american",
        kind: "tv",
    },
    Category {
        id: "korean",
        name: "韩剧",
        collection: "tv_korean",
        kind: "tv",
    },
    Category {
        id: "japanese",
        name: "日剧",
        collection: "tv_japanese",
        kind: "tv",
    },
    Category {
        id: "animation",
        name: "动漫",
        collection: "tv_animation",
        kind: "anime",
    },
    Category {
        id: "variety",
        name: "综艺",
        collection: "tv_variety_show",
        kind: "tv",
    },
    Category {
        id: "showing",
        name: "院线热映",
        collection: "movie_showing",
        kind: "movie",
    },
    Category {
        id: "hot-movies",
        name: "热门电影",
        collection: "movie_hot",
        kind: "movie",
    },
    Category {
        id: "weekly",
        name: "一周口碑电影",
        collection: "movie_weekly_best",
        kind: "movie",
    },
    Category {
        id: "tv-chinese-weekly",
        name: "华语口碑剧集",
        collection: "tv_chinese_best_weekly",
        kind: "tv",
    },
    Category {
        id: "tv-global-weekly",
        name: "全球口碑剧集",
        collection: "tv_global_best_weekly",
        kind: "tv",
    },
    Category {
        id: "show-chinese-weekly",
        name: "国内口碑综艺",
        collection: "show_chinese_best_weekly",
        kind: "tv",
    },
    Category {
        id: "show-global-weekly",
        name: "国外口碑综艺",
        collection: "show_global_best_weekly",
        kind: "tv",
    },
    Category {
        id: "documentary",
        name: "纪录片",
        collection: "tv_documentary",
        kind: "tv",
    },
    Category {
        id: "top250",
        name: "豆瓣 Top250",
        collection: "movie_top250",
        kind: "movie",
    },
];

pub fn category(id: &str) -> Option<&'static Category> {
    CATEGORIES.iter().find(|c| c.id == id)
}

const API_KEY: &str = "0dad551ec0f84ed02907ff5c42e8ec70";
const HMAC_SECRET: &[u8] = b"bf7dddc7c9cfe6f7";
pub const USER_AGENT: &str = "api-client/1 com.douban.frodo/7.22.0.beta9(231) Android/23 \
    product/Mate40 vendor/HUAWEI model/Mate40 brand/HUAWEI rom/android network/wifi \
    platform/mobile";

/// Frodo 签名：base64(HMAC-SHA1(secret, "GET&<urlencode(path)>&<ts>"))。
pub fn sign(path: &str, ts: u64) -> String {
    let msg = format!("GET&{}&{}", percent_encode(path), ts);
    base64_encode(&hmac_sha1(HMAC_SECRET, msg.as_bytes()))
}

/// 单次调用最多 16 个 HTTP 请求：榜单 1 个，海报最多 14 个，留 1 个余量。
/// 前端支持 `next_cursor` 翻页，因此按 14 条一页返回，保证本页每张图都能内嵌。
pub const PAGE_SIZE: usize = 14;

pub fn request_url(cat: &Category, start: usize, count: usize, ts: u64) -> String {
    let path = format!("/api/v2/subject_collection/{}/items", cat.collection);
    format!(
        "https://frodo.douban.com{path}?apiKey={API_KEY}&_ts={ts}&_sig={}&start={start}&count={count}",
        percent_encode(&sign(&path, ts))
    )
}

fn percent_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h[0], h[1], h[2], h[3], h[4]);
        for (i, &word) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A827999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let tmp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(word);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = tmp;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }
    let mut out = [0u8; 20];
    for (i, v) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&v.to_be_bytes());
    }
    out
}

fn hmac_sha1(key: &[u8], msg: &[u8]) -> [u8; 20] {
    let mut block = [0u8; 64];
    if key.len() > 64 {
        block[..20].copy_from_slice(&sha1(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let mut inner: Vec<u8> = block.iter().map(|b| b ^ 0x36).collect();
    inner.extend_from_slice(msg);
    let inner_hash = sha1(&inner);
    let mut outer: Vec<u8> = block.iter().map(|b| b ^ 0x5c).collect();
    outer.extend_from_slice(&inner_hash);
    sha1(&outer)
}

fn base64_encode(data: &[u8]) -> String {
    const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let n = chunk.len();
        let v = (chunk[0] as u32) << 16
            | (*chunk.get(1).unwrap_or(&0) as u32) << 8
            | *chunk.get(2).unwrap_or(&0) as u32;
        out.push(TABLE[(v >> 18) as usize & 63] as char);
        out.push(TABLE[(v >> 12) as usize & 63] as char);
        out.push(if n > 1 {
            TABLE[(v >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if n > 2 {
            TABLE[v as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

#[derive(Deserialize)]
struct Collection {
    #[serde(default)]
    subject_collection_items: Vec<Item>,
}

#[derive(Deserialize)]
struct Item {
    id: String,
    title: String,
    rating: Option<Rating>,
    pic: Option<Pic>,
    cover_url: Option<String>,
    cover: Option<Cover>,
    card_subtitle: Option<String>,
    description: Option<String>,
    rank: Option<u64>,
}

#[derive(Deserialize)]
struct Rating {
    value: Option<f64>,
    #[serde(default)]
    count: u64,
}

#[derive(Deserialize)]
struct Pic {
    large: Option<String>,
    normal: Option<String>,
}

/// 院线热映 / 热门电影等榜单不给 pic 和 cover_url，海报在 cover.url 里。
#[derive(Deserialize)]
struct Cover {
    url: Option<String>,
}

/// 豆瓣图片防盗链：img2/img3/img9 无 Referer 或带外站 Referer 会返回 418/403。
/// 公开图片代理（Photon / wsrv.nl）回源同样被豆瓣拦，所以不再走代理：
/// 由插件带 App UA 抓小图内嵌 data URI（见 lib.rs），失败时保留原始豆瓣地址
/// （img1 上的图浏览器可直连）。非豆瓣图原样返回。
pub fn poster_url(url: &str) -> String {
    url.to_string()
}

const DOUBAN_IMG_HOSTS: [&str; 4] = [
    "img1.doubanio.com",
    "img2.doubanio.com",
    "img3.doubanio.com",
    "img9.doubanio.com",
];

/// 供插件带 App UA 自抓的小图地址：豆瓣图换 s_ratio 小图
/// （实测 Top250 前 40 张 6–44 KB，m_ratio 为 17–146 KB），
/// 非豆瓣图返回 None（不内嵌，走 poster_url 原样）。
pub fn small_poster_url(url: &str) -> Option<String> {
    let host = url.strip_prefix("https://")?.split('/').next()?;
    if !DOUBAN_IMG_HOSTS.contains(&host) {
        return None;
    }
    Some(url.replacen("m_ratio_poster", "s_ratio_poster", 1))
}

/// 把抓到的海报字节做成 data URI。只认 WebP/JPEG/PNG 魔数，
/// 超过 160 KB 不内嵌（防 items_json 膨胀），返回 None 走代理图。
pub fn data_uri(body: &[u8]) -> Option<String> {
    if body.is_empty() || body.len() > 160_000 {
        return None;
    }
    let mime = if body.len() > 12 && &body[0..4] == b"RIFF" && &body[8..12] == b"WEBP" {
        "image/webp"
    } else if body.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "image/jpeg"
    } else if body.starts_with(&[0x89, b'P', b'N', b'G']) {
        "image/png"
    } else {
        return None;
    };
    Some(format!("data:{mime};base64,{}", base64_encode(body)))
}

pub fn items(body: &[u8], limit: usize, kind: &str) -> serde_json::Result<Vec<Value>> {
    let result: Collection = serde_json::from_slice(body)?;
    let mut seen = HashSet::new();
    let rows: Vec<Value> = result
        .subject_collection_items
        .into_iter()
        .filter_map(|it| {
            let title = it.title.trim();
            if it.id.is_empty() || title.is_empty() || !seen.insert(it.id.clone()) {
                return None;
            }
            let score = it
                .rating
                .as_ref()
                .and_then(|r| r.value)
                .filter(|n| *n > 0.0 && *n <= 10.0);
            let subtitle = it.card_subtitle.as_deref().unwrap_or("").trim();
            // card_subtitle 形如 "1994 / 美国 / 剧情 犯罪 / 导演 / 主演"
            let year = subtitle
                .split('/')
                .next()
                .and_then(|y| y.trim().parse::<u16>().ok())
                .filter(|n| (1900..=2100).contains(n));
            let mut overview = String::new();
            if let Some(rank) = it.rank.filter(|r| *r > 0) {
                overview.push_str(&format!("豆瓣第 {rank} 名"));
            }
            if let Some(rating) = &it.rating
                && rating.count > 0
            {
                if !overview.is_empty() {
                    overview.push_str(" · ");
                }
                overview.push_str(&format!("{} 人评分", rating.count));
            }
            if !subtitle.is_empty() {
                if !overview.is_empty() {
                    overview.push_str(" · ");
                }
                overview.push_str(subtitle);
            }
            if let Some(desc) = it
                .description
                .as_deref()
                .map(str::trim)
                .filter(|t| !t.is_empty())
            {
                if !overview.is_empty() {
                    overview.push_str(" · ");
                }
                overview.push_str(desc);
            }
            let pic_url = it
                .pic
                .and_then(|p| p.large.or(p.normal))
                .or(it.cover_url)
                .or_else(|| it.cover.and_then(|c| c.url));
            Some(json!({
                "title": title,
                "media_kind": kind,
                "release_year": year,
                "vote_average": score,
                "douban_id": it.id,
                "poster_url": pic_url.as_deref().map(poster_url),
                // 内部字段：lib.rs 抓图内嵌后会删掉，不给宿主。
                "_poster_src": pic_url.as_deref().and_then(small_poster_url),
                "external_url": format!("https://movie.douban.com/subject/{}/", it.id),
                "overview": overview,
            }))
        })
        .take(limit)
        .collect();
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_matches_python() {
        // Python 实测对拍：hmac.new(b'bf7dddc7c9cfe6f7', b'GET&%2Fapi%2Fv2%2Fsubject_collection%2Fmovie_top250%2Fitems&1766480000', sha1)
        assert_eq!(
            sign("/api/v2/subject_collection/movie_top250/items", 1766480000),
            "Z8+a3c8CKPZ5BV6dPR9OB+DEaRo="
        );
        let url = request_url(category("top250").unwrap(), 14, 14, 1766480000);
        assert!(url.contains("_sig=Z8%2Ba3c8CKPZ5BV6dPR9OB%2BDEaRo%3D"));
        assert!(url.contains("start=14&count=14"));
    }

    #[test]
    fn parses_items_in_rank_order() {
        let fixture = r#"{"subject_collection_items":[
            {"id":"1292052","title":"肖申克的救赎","rank":1,
             "rating":{"value":9.7,"count":3375193},
             "pic":{"large":"https://img3.doubanio.com/view/photo/m_ratio_poster/public/p1.webp"},
             "card_subtitle":"1994 / 美国 / 剧情 犯罪 / 弗兰克·德拉邦特 / 蒂姆·罗宾斯",
             "description":"希望让人自由。"},
            {"id":"1291546","title":"霸王别姬","rank":2,
             "rating":{"value":9.6,"count":2000000},
             "cover_url":"https://img.example/p2.webp",
             "card_subtitle":"1993 / 中国大陆 / 剧情 爱情 / 陈凯歌 / 张国荣"},
            {"id":"1292052","title":"肖申克的救赎","rank":3},
            {"id":"","title":"无 id"}
        ]}"#
        .as_bytes();
        let rows = items(fixture, 40, "movie").unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["title"], "肖申克的救赎");
        assert_eq!(rows[0]["release_year"], 1994);
        assert_eq!(rows[0]["vote_average"], 9.7);
        assert_eq!(
            rows[0]["poster_url"],
            "https://img3.doubanio.com/view/photo/m_ratio_poster/public/p1.webp"
        );
        assert_eq!(rows[1]["poster_url"], "https://img.example/p2.webp");
        assert!(
            rows[0]["overview"]
                .as_str()
                .unwrap()
                .contains("豆瓣第 1 名")
        );
        assert_eq!(items(fixture, 1, "movie").unwrap().len(), 1);
    }

    #[test]
    fn parses_cover_url_when_pic_missing() {
        let fixture = r#"{"subject_collection_items":[
            {"id":"36011202","title":"复仇者联盟5",
             "cover":{"url":"https://img9.doubanio.com/view/photo/m_ratio_poster/public/p2936595686.webp"},
             "card_subtitle":"2026 / 美国 / 动作 科幻"}]}"#
            .as_bytes();
        let rows = items(fixture, 40, "movie").unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(
            rows[0]["poster_url"],
            "https://img9.doubanio.com/view/photo/m_ratio_poster/public/p2936595686.webp"
        );
        assert_eq!(
            rows[0]["_poster_src"],
            "https://img9.doubanio.com/view/photo/s_ratio_poster/public/p2936595686.webp"
        );
    }

    #[test]
    fn small_poster_and_data_uri() {
        assert_eq!(
            small_poster_url("https://img9.doubanio.com/view/photo/m_ratio_poster/public/p1.webp")
                .unwrap(),
            "https://img9.doubanio.com/view/photo/s_ratio_poster/public/p1.webp"
        );
        assert!(small_poster_url("https://img.example/p1.webp").is_none());
        let webp = b"RIFF\x10\x00\x00\x00WEBPVP8 ";
        assert_eq!(
            data_uri(webp).unwrap(),
            format!("data:image/webp;base64,{}", base64_encode(webp))
        );
        assert!(data_uri(b"<html>403</html>").is_none());
        assert!(data_uri(&vec![0xFF, 0xD8, 0xFF]).is_some());
        let mut big = b"RIFF\x10\x00\x00\x00WEBP".to_vec();
        big.resize(160_001, 0);
        assert!(data_uri(&big).is_none());
    }

    #[test]
    fn categories_resolve() {
        assert_eq!(category("weekly").unwrap().collection, "movie_weekly_best");
        assert_eq!(
            category("hot").unwrap().collection,
            "movie_real_time_hotest"
        );
        assert!(category("nope").is_none());
        assert_eq!(category("domestic").unwrap().kind, "tv");
        assert_eq!(category("animation").unwrap().collection, "tv_animation");
        assert_eq!(CATEGORIES.len(), 18);
    }
}
