//! 教父（xn--wcv59z.com）站点接口解析与 PoW 求解。
//!
//! 站点链路（全部实测验证）：
//! 1. `GET /res/pow` → `{N, x, t, challenge_id}`，计算 `y = x^(2^t) mod N`；
//! 2. `POST /res/pow {y, id}` → 换 `browser_verified` Cookie；
//! 3. `GET /res/search?q=` → 搜索结果（列式数组）；
//! 4. `GET /res/downurl/{dir}/{id}?tab=bt` → 磁力 info-hash 列表（列式数组）。
//!
//! 登录用用户在浏览器里拿到的 `app_auth` Cookie，插件不做密码登录，
//! 避免触发站点的账号级「频繁登录」点选验证码风控。

use num_bigint::BigUint;
use num_traits::{Num, One, Zero};
use serde_json::Value;

pub const BASE: &str = "https://www.xn--wcv59z.com";

/// 单次搜索探索的影片数与候选上限。
pub const MAX_MEDIA: usize = 8;
pub const MAX_MAGNETS_PER_MEDIA: usize = 12;
pub const MAX_CANDIDATES: usize = 60;

// ---------------------------------------------------------------------------
// PoW：RSW 时间锁谜题 y = x^(2^t) mod N
// ---------------------------------------------------------------------------

/// 求解 PoW 挑战。`N`/`x` 为 hex 字符串，`t` 为步数。
/// 返回 hex 的 `y`。纯数学，无任何站点秘密。
pub fn solve_pow(n_hex: &str, x_hex: &str, t: u64) -> Option<String> {
    let n = BigUint::from_str_radix(n_hex, 16).ok()?;
    let x = BigUint::from_str_radix(x_hex, 16).ok()?;
    if n.is_zero() || x.is_zero() {
        return None;
    }
    // 指数 2^t 只有最高位是 1，modpow 正好做 t 次平方。
    let exponent = BigUint::one() << usize::try_from(t).ok()?;
    let y = x.modpow(&exponent, &n);
    Some(format!("{y:x}"))
}

/// 挑战页识别：站点在未通过 PoW 时返回的小 HTML 页。
pub fn is_challenge(body: &str) -> bool {
    body.contains("浏览器安全验证") || body.contains("powSolve")
}

/// 未登录受限页识别：`app_auth` 缺失或失效时的 SPA 页。
pub fn is_not_logged_in(body: &str) -> bool {
    body.contains("未登录，访问受限")
}

/// 从挑战页 HTML 里取内嵌的 `window.powChallengeId`（可能没有）。
pub fn extract_challenge_id(html: &str) -> Option<String> {
    let needle = "window.powChallengeId";
    let start = html.find(needle)? + needle.len();
    let rest = html[start..].trim_start().strip_prefix('=')?.trim_start();
    let quote = rest.chars().next()?;
    if quote != '\'' && quote != '"' {
        return None;
    }
    let rest = &rest[quote.len_utf8()..];
    let end = rest.find(quote)?;
    let value = &rest[..end];
    (!value.is_empty()).then(|| value.to_owned())
}

/// 从 PoW 提交响应的 Set-Cookie 里取 `browser_verified`。
pub fn browser_verified_from(headers: &[(String, String)]) -> Option<String> {
    headers
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case("set-cookie"))
        .find_map(|(_, v)| cookie_value(v, "browser_verified"))
}

pub fn cookie_value(header: &str, name: &str) -> Option<String> {
    for part in header.split(';') {
        let part = part.trim();
        let (k, v) = part.split_once('=')?;
        if k.trim().eq_ignore_ascii_case(name) {
            let value = v.trim();
            if !value.is_empty() {
                return Some(value.to_owned());
            }
        }
    }
    None
}

// ---------------------------------------------------------------------------
// 搜索结果解析
// ---------------------------------------------------------------------------

/// 站内一部影片（搜索结果的一行）。
#[derive(Debug, Clone, PartialEq)]
pub struct SiteMedia {
    /// 站点短 ID（如 `Mw47`），详情与资源接口都用它。
    pub id: String,
    /// `mv` / `tv` / `ac`。
    pub dir: String,
    /// 中文标题。
    pub title: String,
    /// 原名/外文名。
    pub name: String,
    pub year: Option<u16>,
    /// 豆瓣评分（可能缺失）。
    pub douban: Option<f64>,
}

/// `inlist` 是「列式数组」：`title[]`/`i[]`/`d[]` 等按索引对齐。
pub fn parse_search(body: &str) -> Result<Vec<SiteMedia>, String> {
    let value: Value = serde_json::from_str(body).map_err(|e| format!("搜索结果不是 JSON: {e}"))?;
    let list = value
        .get("inlist")
        .and_then(Value::as_object)
        .ok_or("搜索结果缺少 inlist")?;
    let empty: [Value; 0] = [];
    let column = |name: &str| -> &[Value] {
        list.get(name)
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&empty)
    };
    let ids = column("i");
    let dirs = column("d");
    let titles = column("title");
    let names = column("name");
    let years = column("year");
    let douban: &[Value] = list
        .get("pf")
        .and_then(|pf| pf.get("db"))
        .and_then(|db| db.get("s"))
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&empty);
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let out = ids
        .iter()
        .enumerate()
        .filter_map(|(idx, id)| {
            let id = id.as_str()?.trim().to_owned();
            if id.is_empty() {
                return None;
            }
            let dir = dirs
                .get(idx)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let title = titles
                .get(idx)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .to_owned();
            let name = names
                .get(idx)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .to_owned();
            let year = years
                .get(idx)
                .and_then(Value::as_u64)
                .and_then(|y| u16::try_from(y).ok());
            let douban = douban.get(idx).and_then(Value::as_f64).filter(|s| *s > 0.0);
            Some(SiteMedia {
                id,
                dir,
                title,
                name,
                year,
                douban,
            })
        })
        .collect();
    Ok(out)
}

/// 按搜索词与 Meridian 的媒体类型过滤排序：类型匹配优先，标题前缀/包含次之，评分高者靠前。
pub fn rank_media(media: Vec<SiteMedia>, keyword: &str, kind: Option<&str>) -> Vec<SiteMedia> {
    let kw = keyword.to_lowercase();
    let scored = media
        .into_iter()
        .filter(|m| kind.is_none_or(|k| dir_matches(&m.dir, k)))
        .map(|m| {
            let title_l = m.title.to_lowercase();
            let name_l = m.name.to_lowercase();
            let mut score = 0i64;
            if title_l == kw || name_l == kw {
                score += 100;
            } else if title_l.starts_with(&kw) || name_l.starts_with(&kw) {
                score += 60;
            } else if title_l.contains(&kw) || name_l.contains(&kw) {
                score += 30;
            }
            if let Some(d) = m.douban {
                score += (d * 2.0) as i64;
            }
            (score, m)
        })
        .collect::<Vec<_>>();
    let mut scored = scored;
    scored.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    scored.into_iter().map(|(_, m)| m).collect()
}

fn dir_matches(dir: &str, kind: &str) -> bool {
    match kind {
        "movie" => dir == "mv",
        "tv" => dir == "tv",
        "anime" => dir == "ac" || dir == "tv",
        _ => true,
    }
}

// ---------------------------------------------------------------------------
// 资源列表解析
// ---------------------------------------------------------------------------

/// 一条磁力资源。
#[derive(Debug, Clone, PartialEq)]
pub struct SiteResource {
    /// 40 位 info-hash（`m` 列），磁力直接由它拼出。
    pub hash: String,
    /// 发布标题（`t` 列）。
    pub title: String,
    /// 体积（`s` 列，如 `17.61G`），解析成字节数。
    pub size_bytes: Option<u64>,
    /// 从标题识别的分辨率。
    pub resolution: Option<String>,
    /// 站点画质分类（`p` 列经 `type.a/b` 映射，如「中字4K」「原盘」）。
    pub quality_label: Option<String>,
    /// 资源短 ID（`u` 列）。
    pub resource_id: Option<String>,
}

/// `downlist` 同样是列式数组。
pub fn parse_downurl(body: &str) -> Result<Vec<SiteResource>, String> {
    let value: Value = serde_json::from_str(body).map_err(|e| format!("资源结果不是 JSON: {e}"))?;
    let code = value.get("code").and_then(Value::as_u64).unwrap_or(0);
    if code != 200 {
        let msg = value
            .get("msg")
            .and_then(Value::as_str)
            .unwrap_or("未知错误");
        return Err(format!("资源接口返回 {code}: {msg}"));
    }
    let list = value
        .get("downlist")
        .and_then(|d| d.get("list"))
        .and_then(Value::as_object)
        .ok_or("资源结果缺少 downlist.list")?;
    // 画质标记 → 分类名（type.b[i] 对应 type.a[i]）。
    let quality_map: Vec<(String, String)> = {
        let marks = value
            .get("downlist")
            .and_then(|d| d.get("type"))
            .and_then(|t| t.get("b"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let names = value
            .get("downlist")
            .and_then(|d| d.get("type"))
            .and_then(|t| t.get("a"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        marks
            .iter()
            .zip(names.iter())
            .filter_map(|(m, n)| Some((m.as_str()?.to_owned(), n.as_str()?.to_owned())))
            .collect()
    };
    let empty: [Value; 0] = [];
    let column = |name: &str| -> &[Value] {
        list.get(name)
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&empty)
    };
    let hashes = column("m");
    let titles = column("t");
    let sizes = column("s");
    let marks = column("p");
    let res_ids = column("u");
    let out = hashes
        .iter()
        .enumerate()
        .filter_map(|(idx, hash)| {
            let hash = hash.as_str()?.trim().to_ascii_lowercase();
            if hash.len() != 40 || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
                return None;
            }
            let title = titles
                .get(idx)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .to_owned();
            let size_bytes = sizes.get(idx).and_then(Value::as_str).and_then(parse_size);
            let mark = marks.get(idx).and_then(Value::as_str).unwrap_or("");
            let quality_label = quality_map
                .iter()
                .find(|(m, _)| m == mark)
                .map(|(_, n)| n.clone())
                .filter(|n| !n.is_empty() && n != "未知");
            let resource_id = res_ids
                .get(idx)
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            let resolution = resolution(&title).or_else(|| {
                quality_label.as_deref().and_then(|q| {
                    if q.contains("4K") {
                        Some("4K".into())
                    } else if q.contains("1080") {
                        Some("1080P".into())
                    } else if q.contains("720") {
                        Some("720P".into())
                    } else {
                        None
                    }
                })
            });
            Some(SiteResource {
                hash,
                title,
                size_bytes,
                resolution,
                quality_label,
                resource_id,
            })
        })
        .collect();
    Ok(out)
}

/// 磁力链接：hash + 发布标题作为显示名（空格转点，保留中英文与常见标点）。
pub fn magnet_url(hash: &str, title: &str) -> String {
    let dn: String = title
        .trim()
        .chars()
        .map(|c| if c.is_whitespace() { '.' } else { c })
        .filter(|c| {
            !c.is_ascii()
                || c.is_ascii_alphanumeric()
                || matches!(c, '.' | '-' | '_' | '(' | ')' | '[' | ']' | '@')
        })
        .collect();
    format!("magnet:?xt=urn:btih:{hash}&dn={dn}")
}

/// 解析站点体积字符串（`17.61G`、`2.32G`、`850M`、`1.2T`、`698.35MB`）。
pub fn parse_size(raw: &str) -> Option<u64> {
    let text = raw.trim().trim_end_matches('B').trim();
    let split = text
        .char_indices()
        .find(|(_, c)| c.is_ascii_alphabetic())
        .map(|(i, _)| i)?;
    let (number, unit) = text.split_at(split);
    let value = number.trim().parse::<f64>().ok()?;
    if value <= 0.0 {
        return None;
    }
    let factor = match unit.trim().to_ascii_uppercase().as_str() {
        "T" => 1024u64.pow(4),
        "G" => 1024u64.pow(3),
        "M" => 1024u64.pow(2),
        "K" => 1024,
        _ => return None,
    };
    Some((value * factor as f64) as u64)
}

/// 从发布标题识别分辨率（与猫寻插件口径一致）。
pub fn resolution(title: &str) -> Option<String> {
    let lower = title.to_ascii_lowercase();
    if lower.contains("2160p") || lower.contains("4k") || lower.contains("uhd") {
        return Some("4K".into());
    }
    if lower.contains("1080p") || lower.contains("1080i") || lower.contains("fhd") {
        return Some("1080P".into());
    }
    if lower.contains("720p") {
        return Some("720P".into());
    }
    if lower.contains("480p") {
        return Some("480P".into());
    }
    None
}

/// 从画质分类标签里读字幕信息（如「中字4K」→「中字」）。
pub fn subtitle_from_quality(label: &str) -> Option<String> {
    if label.contains("中字") {
        Some("中字".into())
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// 测试
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pow_matches_reference_math() {
        // python: pow(0x9, 1 << 8, 0x10001) == 0x36a3
        let y = solve_pow("10001", "9", 8).unwrap();
        assert_eq!(y, "36a3");
    }

    #[test]
    fn pow_tiny_challenge() {
        // python: pow(0x2, 1 << 3, 0xffff) == 0x100
        let y = solve_pow("ffff", "2", 3).unwrap();
        assert_eq!(y, "100");
    }

    #[test]
    fn challenge_detection() {
        assert!(is_challenge("<title>浏览器安全验证</title>"));
        assert!(is_challenge(
            "<script src=\"/static/cache/js/powSolve.js\">"
        ));
        assert!(!is_challenge("<title>Loading...</title>"));
    }

    #[test]
    fn not_logged_in_detection() {
        assert!(is_not_logged_in("<title>未登录，访问受限</title>"));
        assert!(!is_not_logged_in("<title>Loading...</title>"));
    }

    #[test]
    fn challenge_id_extraction() {
        let html = "<script>window.powChallengeId='abc123';</script>";
        assert_eq!(extract_challenge_id(html).as_deref(), Some("abc123"));
        assert_eq!(extract_challenge_id("<html>no id</html>"), None);
    }

    #[test]
    fn browser_verified_cookie() {
        let headers = vec![(
            "set-cookie".into(),
            "browser_verified=abc123; Path=/; Max-Age=86400".into(),
        )];
        assert_eq!(browser_verified_from(&headers).as_deref(), Some("abc123"));
    }

    #[test]
    fn search_fixture() {
        let raw = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/search.json"
        ))
        .unwrap();
        let media = parse_search(&raw).unwrap();
        assert!(!media.is_empty());
        let spider = media.iter().find(|m| m.id == "Mw47").unwrap();
        assert_eq!(spider.title, "蜘蛛侠");
        assert_eq!(spider.dir, "mv");
        assert_eq!(spider.year, Some(2002));
        assert_eq!(spider.douban, Some(8.1));
    }

    #[test]
    fn rank_prefers_exact_and_kind() {
        let media = vec![
            SiteMedia {
                id: "a".into(),
                dir: "mv".into(),
                title: "蜘蛛侠2".into(),
                name: "Spider-Man 2".into(),
                year: None,
                douban: None,
            },
            SiteMedia {
                id: "b".into(),
                dir: "mv".into(),
                title: "蜘蛛侠".into(),
                name: "Spider-Man".into(),
                year: None,
                douban: None,
            },
            SiteMedia {
                id: "c".into(),
                dir: "tv".into(),
                title: "蜘蛛侠 第一季".into(),
                name: "Spider-Man S1".into(),
                year: None,
                douban: None,
            },
        ];
        let ranked = rank_media(media.clone(), "蜘蛛侠", Some("movie"));
        assert_eq!(ranked[0].id, "b");
        assert!(!ranked.iter().any(|m| m.id == "c"));
        let all = rank_media(media, "蜘蛛侠", None);
        assert_eq!(all.len(), 3);
    }

    #[test]
    fn downurl_fixture() {
        let raw = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/downurl_bt.json"
        ))
        .unwrap();
        let resources = parse_downurl(&raw).unwrap();
        assert_eq!(resources.len(), 95);
        let first = &resources[0];
        assert_eq!(first.hash, "6b0fa42728f6af0f619c2058381377b30edc0244");
        assert_eq!(first.resolution.as_deref(), Some("4K"));
        assert_eq!(first.quality_label.as_deref(), Some("4K"));
        assert_eq!(
            first.size_bytes,
            Some((17.61 * 1024f64 * 1024.0 * 1024.0) as u64)
        );
        assert_eq!(first.resource_id.as_deref(), Some("W4Mjm"));
        assert!(resources.iter().any(|r| r.quality_label.is_some()));
    }

    #[test]
    fn size_parsing() {
        assert_eq!(
            parse_size("17.61G"),
            Some((17.61 * 1024f64 * 1024.0 * 1024.0) as u64)
        );
        assert_eq!(
            parse_size("850M").unwrap(),
            (850.0 * 1024.0 * 1024.0) as u64
        );
        assert_eq!(
            parse_size("1.2T").unwrap(),
            (1.2 * 1024f64 * 1024.0 * 1024.0 * 1024.0) as u64
        );
        assert_eq!(parse_size("0G"), None);
        assert_eq!(parse_size(""), None);
    }

    #[test]
    fn magnet_construction() {
        let m = magnet_url(
            "6b0fa42728f6af0f619c2058381377b30edc0244",
            "Spider-Man 2002",
        );
        assert!(m.starts_with(
            "magnet:?xt=urn:btih:6b0fa42728f6af0f619c2058381377b30edc0244&dn=Spider-Man.2002"
        ));
    }
}
