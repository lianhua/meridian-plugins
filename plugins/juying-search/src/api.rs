//! Host-independent parsing and URL building for the Juying personal read API.

use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde_json::{Value, json};
use url::Url;

pub const MAX_MOVIES: usize = 8;
pub const MAX_CANDIDATES: usize = 50;
pub const CACHE_TTL_SECS: i64 = 900;
pub const RESOURCE_PAGE_SIZE: usize = 50;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiError {
    pub code: String,
    pub message: String,
    pub retryable: bool,
}

impl ApiError {
    pub fn new(code: &str, message: &str, retryable: bool) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            retryable,
        }
    }

    pub fn bad_response() -> Self {
        Self::new("BAD_RESPONSE", "聚影返回了无法解析的响应", false)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Movie {
    pub id: u64,
    pub title: String,
    pub original_title: Option<String>,
    pub release_year: Option<u16>,
    pub movie_type: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resource {
    pub link: String,
    pub resource_type_display: Option<String>,
    pub resolution: Option<String>,
    pub source_display: Option<String>,
    pub subtitle_language: Option<String>,
    pub subtitle_type: Option<String>,
    pub description: Option<String>,
    pub file_size: Option<String>,
    pub season_span: Option<String>,
    pub episode_range: Option<String>,
    pub package_kind: Option<String>,
    pub badges: Vec<String>,
    pub extraction_code: Option<String>,
    pub coverage: Option<String>,
    pub episode_hint: Option<String>,
    pub created_date: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub id: String,
    pub title: String,
    pub link: String,
    pub size_bytes: Option<u64>,
    pub resolution: Option<String>,
    pub source_tag: Option<String>,
    pub subtitle_tag: Option<String>,
    pub share_code: Option<String>,
    pub extra_json: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CacheEntry {
    pub at: i64,
    pub data: Value,
}

/// Only the two documented routes are allowed.
pub fn base(route: Option<&str>) -> &'static str {
    match route.map(str::trim) {
        Some("jying.top") => "https://jying.top",
        _ => "https://www.jying.top",
    }
}

pub fn search_path(keyword: &str, kind: Option<&str>) -> String {
    let mut path = format!(
        "/api/read/v1/movies/?q={}&page=1&page_size=20",
        utf8_percent_encode(keyword.trim(), NON_ALPHANUMERIC)
    );
    if let Some(kind) =
        kind.filter(|k| matches!(*k, "movie" | "tv" | "anime" | "doc" | "variety" | "other"))
    {
        path.push_str("&type=");
        path.push_str(kind);
    }
    path
}

pub fn resource_path(id: u64) -> String {
    format!(
        "/api/read/v1/movie/{id}/resources/?page=1&page_size={RESOURCE_PAGE_SIZE}\
         &include_specs=true"
    )
}

fn field<'a>(value: &'a Value, keys: &[&str]) -> Option<&'a Value> {
    keys.iter()
        .find_map(|key| value.get(*key).filter(|v| !v.is_null()))
}

fn text(value: &Value, keys: &[&str]) -> Option<String> {
    field(value, keys)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn number(value: &Value, keys: &[&str]) -> Option<u64> {
    field(value, keys).and_then(Value::as_u64)
}

fn clean(raw: Option<String>) -> Option<String> {
    raw.filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("null"))
}

fn spec_text(specs: &Value, keys: &[&str]) -> Option<String> {
    specs
        .as_object()
        .and_then(|map| {
            keys.iter()
                .find_map(|key| map.get(*key).and_then(Value::as_str))
        })
        .and_then(|s| clean(Some(s.trim().to_owned())))
}

fn badges(item: &Value) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(list) = field(item, &["spec_badges"]).and_then(Value::as_array) {
        for value in list {
            if let Some(label) = value.as_str() {
                let label = label.trim();
                if !label.is_empty() && !out.iter().any(|existing: &String| existing == label) {
                    out.push(label.to_owned());
                }
            }
        }
    }
    let mut seen: Vec<String> = Vec::new();
    for label in out {
        if !seen.iter().any(|existing| {
            existing.eq_ignore_ascii_case(&label) || label.contains(existing.as_str())
        }) {
            seen.push(label);
        }
    }
    out = seen;
    if out.is_empty()
        && let Some(items) = field(item, &["spec_badge_items"]).and_then(Value::as_array)
    {
        for entry in items {
            if let Some(label) = text(entry, &["label"]) {
                out.push(label);
            }
        }
    }
    out
}

/// Formats the site's verified/observed/claimed episode coverage the same way
/// the web UI does (e.g. "核实 · 第 1 季 · 1–15 集").
fn coverage_text(item: &Value) -> Option<String> {
    let coverage = field(item, &["coverage", "package_coverage"])?;
    let coverage = coverage.as_object()?;
    if coverage
        .get("risks")
        .and_then(Value::as_array)
        .is_some_and(|risks| risks.iter().any(|r| r.as_str() == Some("season_conflict")))
    {
        return Some("季号与目录不一致，待核对".into());
    }
    let (source, map) = if let Some(obj) = coverage.get("verified").and_then(Value::as_object)
        && !obj.is_empty()
    {
        ("核实", obj)
    } else if let Some(obj) = coverage.get("observed").and_then(Value::as_object)
        && !obj.is_empty()
    {
        ("目录", obj)
    } else {
        let claimed = coverage
            .get("structured_claimed")
            .or_else(|| coverage.get("claimed"))
            .and_then(Value::as_object);
        ("标注", claimed?)
    };
    let mut segments = Vec::new();
    for (season, numbers) in map {
        let episodes = numbers.as_array()?;
        let mut sorted: Vec<u32> = episodes
            .iter()
            .filter_map(Value::as_u64)
            .filter_map(|n| u32::try_from(n).ok())
            .collect();
        if sorted.is_empty() {
            continue;
        }
        sorted.sort_unstable();
        sorted.dedup();
        let mut ranges = Vec::new();
        let mut i = 0;
        while i < sorted.len() {
            let start = sorted[i];
            let mut end = start;
            while i + 1 < sorted.len() && sorted[i + 1] == end + 1 {
                i += 1;
                end = sorted[i];
            }
            ranges.push(if start == end {
                start.to_string()
            } else {
                format!("{start}–{end}")
            });
            i += 1;
        }
        let season_label = if season == "?" {
            "季号待核".to_owned()
        } else {
            format!("第 {season} 季")
        };
        segments.push(format!("{season_label} · {} 集", ranges.join("、")));
    }
    if segments.is_empty()
        && let Some(seasons) = coverage.get("seasons").and_then(Value::as_array)
    {
        let list: Vec<String> = seasons
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        if !list.is_empty() {
            segments.push(format!("第 {} 季", list.join("、")));
        }
    }
    if segments.is_empty() {
        return None;
    }
    Some(format!("{source} · {}", segments.join(" / ")))
}

/// Normalizes `s1e01-s1e15`, `S01E01~S01E15`, `1x01-1x15` and similar
/// episode strings into a readable `S01 E01–E15` label.
fn normalize_episode_span(raw: &str) -> Option<String> {
    let text = raw.trim();
    let re = regex_lite::Regex::new(concat!(
        r"(?:[sS](\d{1,2})[ ._-]*[eE]|(\d{1,2})[xX])(\d{1,3})",
        r"[ ._-]*(?:-|–|~|至)[ ._-]*",
        r"(?:[sS]\d{1,2}[ ._-]*[eE]|\d{1,2}[xX])?(\d{1,3})",
    ))
    .ok()?;
    let caps = re.captures(text)?;
    let season = caps
        .get(1)
        .or_else(|| caps.get(2))
        .and_then(|m| m.as_str().parse::<u32>().ok());
    let start = caps.get(3)?.as_str().parse::<u32>().ok()?;
    let end = caps.get(4)?.as_str().parse::<u32>().ok()?;
    if end < start {
        return None;
    }
    let prefix = season.map(|s| format!("S{s:02} ")).unwrap_or_default();
    Some(if start == end {
        format!("{prefix}E{start:02}")
    } else {
        format!("{prefix}E{start:02}–E{end:02}")
    })
}

fn episode_hint(item: &Value, specs: &Value) -> Option<String> {
    for value in [
        text(item, &["episode_range", "episodes", "season_span"]),
        spec_text(specs, &["episode_range", "episodes", "season_span"]),
        text(
            item,
            &[
                "detected_filename",
                "resource_description",
                "description",
                "title",
            ],
        ),
    ] {
        if let Some(raw) = value
            && let Some(normalized) = normalize_episode_span(&raw)
        {
            return Some(normalized);
        }
    }
    None
}

/// Keeps the calendar day from an RFC 3339 timestamp such as
/// `2026-04-01T15:20:00+08:00`, or a ten-digit date string.
fn created_date(item: &Value, specs: &Value) -> Option<String> {
    let raw = text(
        item,
        &[
            "created_at",
            "added_at",
            "share_date",
            "published_at",
            "created_date",
        ],
    )
    .or_else(|| {
        spec_text(
            specs,
            &[
                "created_at",
                "added_at",
                "share_date",
                "published_at",
                "created_date",
            ],
        )
    })?;
    let day: String = raw.chars().take(10).collect();
    let bytes = day.as_bytes();
    let valid = bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes[..4].iter().all(u8::is_ascii_digit)
        && bytes[5..7].iter().all(u8::is_ascii_digit)
        && bytes[8..10].iter().all(u8::is_ascii_digit);
    valid.then_some(day)
}

pub fn parse_size(raw: &str) -> Option<u64> {
    let raw = raw.trim();
    let split = raw.find(|ch: char| ch.is_ascii_alphabetic())?;
    let amount: f64 = raw[..split].trim().parse().ok()?;
    let unit = raw[split..].to_ascii_uppercase();
    let factor = match unit.as_str() {
        "B" => 1.0,
        "KB" | "KIB" => 1024.0,
        "MB" | "MIB" => 1024.0 * 1024.0,
        "GB" | "GIB" => 1024.0 * 1024.0 * 1024.0,
        "TB" | "TIB" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    (amount > 0.0 && amount.is_finite()).then_some((amount * factor) as u64)
}

pub fn parse_movies(data: &Value) -> Vec<Movie> {
    let Some(items) = field(data, &["movies", "items", "results"]).and_then(Value::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let id = number(item, &["id"])?;
            let title = text(item, &["title", "name"])?;
            let release_year =
                number(item, &["release_year", "year"]).and_then(|y| u16::try_from(y).ok());
            Some(Movie {
                id,
                title,
                original_title: text(item, &["original_title"]),
                release_year,
                movie_type: text(item, &["movie_type", "type"]),
            })
        })
        .collect()
}

pub fn parse_resources(data: &Value) -> Vec<Resource> {
    let items = match data {
        Value::Array(items) => items.as_slice(),
        _ => field(data, &["resources", "items", "results", "data"])
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]),
    };
    items
        .iter()
        .filter_map(|item| {
            let link = text(item, &["share_link", "link", "url", "magnet"])?;
            let exposed = item
                .get("link_exposed")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let link = if exposed {
                safe_link(&link)
            } else {
                String::new()
            };
            let specs = field(item, &["specs"]).unwrap_or(&Value::Null);
            let file_size =
                clean(text(item, &["file_size"]).or_else(|| spec_text(specs, &["file_size"])));
            let season_span = clean(
                text(item, &["season_span", "season"])
                    .or_else(|| spec_text(specs, &["season_span", "season"])),
            );
            let episode_range = clean(
                text(item, &["episode_range", "episodes"])
                    .or_else(|| spec_text(specs, &["episode_range", "episodes"])),
            );
            let hint = episode_hint(item, specs);
            let coverage = coverage_text(item);
            let date = created_date(item, specs);
            Some(Resource {
                link,
                resource_type_display: clean(text(item, &["resource_type_display"])),
                resolution: clean(text(item, &["resolution_display"]).or_else(|| {
                    text(item, &["resolution"]).or_else(|| spec_text(specs, &["resolution"]))
                })),
                source_display: clean(
                    text(item, &["source_display"]).or_else(|| {
                        text(item, &["source"]).or_else(|| spec_text(specs, &["source"]))
                    }),
                ),
                subtitle_language: clean(
                    text(item, &["subtitle_language_display"])
                        .or_else(|| text(item, &["subtitle_language"]))
                        .or_else(|| spec_text(specs, &["subtitle_language"])),
                ),
                subtitle_type: clean(
                    text(item, &["subtitle_type_display"])
                        .or_else(|| text(item, &["subtitle_type"]))
                        .or_else(|| spec_text(specs, &["subtitle_type"])),
                ),
                description: clean(
                    text(item, &["description", "resource_description"])
                        .or_else(|| text(item, &["title"])),
                ),
                file_size,
                season_span,
                episode_range,
                package_kind: clean(text(item, &["package_kind_display", "package_kind"])),
                badges: badges(item),
                extraction_code: clean(text(item, &["extraction_code"])),
                coverage,
                episode_hint: hint,
                created_date: date,
            })
        })
        .collect()
}

fn safe_link(raw: &str) -> String {
    let raw = raw.trim();
    if raw.len() > 4096 || raw.chars().any(|ch| ch.is_control() || ch.is_whitespace()) {
        return String::new();
    }
    if raw.starts_with("magnet:?")
        && Url::parse(raw).is_ok_and(|u| u.scheme() == "magnet" && !u.has_authority())
    {
        return raw.to_owned();
    }
    if let Ok(url) = Url::parse(raw)
        && url.scheme() == "https"
        && url.has_host()
        && url.username().is_empty()
        && url.password().is_none()
    {
        return url.into();
    }
    String::new()
}

fn share_code(link: &str) -> Option<String> {
    let url = Url::parse(link).ok()?;
    if url.scheme() != "https" || !matches!(url.host_str(), Some("115.com" | "www.115.com")) {
        return None;
    }
    let path = url.path().strip_prefix("/s/")?;
    let code = path.strip_suffix('/').unwrap_or(path);
    (!code.is_empty() && code.len() <= 64 && code.bytes().all(|b| b.is_ascii_alphanumeric()))
        .then(|| code.to_owned())
}

fn contains_ignore_ascii_case(haystack: &str, needle: &str) -> bool {
    haystack
        .to_ascii_lowercase()
        .contains(&needle.to_ascii_lowercase())
}

fn clean_label(raw: &str) -> String {
    raw.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim_matches(|ch| ch == '·' || ch == ' ' || ch == '-')
        .trim()
        .to_owned()
}

fn resource_label(resource: &Resource) -> Option<String> {
    if let Some(label) = resource.description.as_deref() {
        let cleaned = clean_label(label);
        if cleaned.len() >= 2 {
            return Some(cleaned);
        }
    }
    if !resource.badges.is_empty() {
        return Some(clean_label(&resource.badges.join(" · ")));
    }
    let mut parts = Vec::new();
    for part in [
        resource.file_size.as_deref(),
        resource.resolution.as_deref(),
        resource.resource_type_display.as_deref(),
        resource.source_display.as_deref(),
    ] {
        if let Some(part) = part
            && !parts.iter().any(|existing: &String| existing == part)
        {
            parts.push((*part).to_owned());
        }
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

fn episode_value(raw: &str) -> Option<u32> {
    let digits = raw.trim().split(|ch: char| !ch.is_ascii_digit()).next()?;
    if digits.is_empty() {
        return None;
    }
    digits.parse::<u32>().ok()
}

/// Higher score means the resource is a better match for this Meridian query.
pub fn resource_score(resource: &Resource, season: Option<u32>, episode: Option<u32>) -> i64 {
    let mut score = 0;
    if let Some(want) = season {
        let span = resource
            .season_span
            .as_deref()
            .or(resource.episode_range.as_deref());
        if let Some(span) = span {
            let want_s = want.to_string();
            if contains_ignore_ascii_case(span, &want_s)
                || (want == 1 && contains_ignore_ascii_case(span, "S1"))
            {
                score += 50;
            } else {
                score -= 60;
            }
        }
        if let Some(kind) = resource.package_kind.as_deref()
            && (kind == "single_episode" || kind == "multi_season" || kind == "season_pack")
        {
            score += 10;
        }
    }
    if let Some(want) = episode {
        let range = resource.episode_range.as_deref();
        if let Some(range) = range {
            let want_e = want.to_string();
            if contains_ignore_ascii_case(range, &want_e) {
                score += 40;
            } else if let Some(start) = episode_value(range) {
                let end = range
                    .rsplit(|ch: char| !ch.is_ascii_digit())
                    .next()
                    .and_then(|s| s.parse::<u32>().ok());
                if end.is_some_and(|end| want >= start && want <= end) {
                    score += 40;
                } else {
                    score -= 40;
                }
            } else {
                score -= 30;
            }
        }
        if resource.package_kind.as_deref() == Some("single_episode") {
            score += 15;
        }
    }
    if let Some(bytes) = resource.file_size.as_deref().and_then(parse_size) {
        score += (bytes / (1024 * 1024 * 1024)).min(50) as i64;
    }
    if resource.badges.iter().any(|b| {
        contains_ignore_ascii_case(b, "杜比视界") || contains_ignore_ascii_case(b, "REMUX")
    }) {
        score += 5;
    }
    score
}

pub fn candidate(movie: &Movie, resource: &Resource, index: usize) -> Option<Candidate> {
    if resource.link.is_empty() {
        return None;
    }
    let mut parts: Vec<String> = vec![movie.title.clone()];
    if let Some(coverage) = resource.coverage.as_deref() {
        parts.push(clean_label(coverage));
    } else if let Some(hint) = resource.episode_hint.as_deref() {
        parts.push(clean_label(hint));
    } else {
        if let Some(span) = resource.season_span.as_deref() {
            parts.push(clean_label(span));
        }
        if let Some(range) = resource.episode_range.as_deref() {
            parts.push(clean_label(range));
        }
    }
    if let Some(label) = resource_label(resource)
        && !parts.iter().any(|p| contains_ignore_ascii_case(p, &label))
    {
        parts.push(label);
    }
    for part in [
        resource.resolution.as_deref(),
        resource.resource_type_display.as_deref(),
    ] {
        if let Some(part) = part
            && !parts.iter().any(|p| contains_ignore_ascii_case(p, part))
        {
            parts.push((*part).to_owned());
        }
    }
    if let Some(date) = resource.created_date.as_deref() {
        parts.push(date.to_owned());
    }
    let title: String = clean_label(&parts.join(" · ")).chars().take(180).collect();
    let subtitle_tag = match (
        resource.subtitle_language.as_deref(),
        resource.subtitle_type.as_deref(),
    ) {
        (Some(lang), Some(kind)) => Some(format!("{lang}/{kind}")),
        (Some(lang), None) | (None, Some(lang)) => Some(lang.to_owned()),
        _ => None,
    };
    let extra = json!({
        "movie_id": movie.id,
        "provider": "juying",
        "description": resource.description,
        "file_size": resource.file_size,
        "season_span": resource.season_span,
        "episode_range": resource.episode_range,
        "package_kind": resource.package_kind,
        "spec_badges": resource.badges,
        "extraction_code": resource.extraction_code,
        "coverage": resource.coverage,
        "episode_hint": resource.episode_hint,
        "created_date": resource.created_date,
    });
    Some(Candidate {
        id: format!("juying:{}:{}", movie.id, index),
        title,
        link: resource.link.clone(),
        size_bytes: resource.file_size.as_deref().and_then(parse_size),
        resolution: resource.resolution.clone(),
        source_tag: resource.source_display.clone(),
        subtitle_tag,
        share_code: share_code(&resource.link),
        extra_json: Some(extra.to_string()),
    })
}

pub fn response_error(status: u16, body: &str, retry_after: Option<u32>) -> ApiError {
    let parsed: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let code = text(&parsed, &["code"]).unwrap_or_default();
    let message = text(&parsed, &["message", "detail"]).unwrap_or_default();
    let wait = retry_after
        .map(|s| format!("，请按提示等待 {s} 秒后重试"))
        .unwrap_or_default();
    match (status, code.as_str()) {
        (401, "invalid_api_key") => ApiError::new(
            "INVALID_API_KEY",
            "聚影 API Key 无效或已撤销，请在个人首页 · 接入重新获取",
            false,
        ),
        (403, "api_key_disabled") => ApiError::new(
            "API_KEY_DISABLED",
            "聚影 API Key 已停用，请到个人首页提交申诉",
            false,
        ),
        (429, "api_key_cooldown") => ApiError::new(
            "API_KEY_COOLDOWN",
            &format!("聚影 API Key 触发异常保护，正在冷静期{wait}"),
            true,
        ),
        (429, _) => ApiError::new("RATE_LIMITED", &format!("聚影请求受限{wait}"), true),
        (503, _) => ApiError::new("SERVICE_UNAVAILABLE", "聚影服务暂时繁忙，请稍后再试", true),
        (401 | 403, _) => ApiError::new(
            "AUTH_FAILED",
            &if message.is_empty() {
                "聚影鉴权失败，请检查个人 API Key".to_owned()
            } else {
                format!("聚影鉴权失败：{message}")
            },
            false,
        ),
        _ => ApiError::new(
            "API_ERROR",
            &if message.is_empty() {
                format!("聚影接口返回 {status}")
            } else {
                format!("聚影接口错误（{code}）：{message}")
            },
            status >= 500,
        ),
    }
}

pub fn checkin_summary(data: &Value) -> String {
    if text(data, &["status"]).as_deref() != Some("success") {
        let code = text(data, &["code"]).unwrap_or_else(|| "unknown".into());
        let message = text(data, &["message"]).unwrap_or_else(|| "未知错误".into());
        return format!("签到失败：{code} {message}");
    }
    let points = number(
        data,
        &[
            "points_awarded",
            "points",
            "reward",
            "points_earned",
            "gain",
        ],
    );
    let balance = number(data, &["balance", "total_points", "points_after"]);
    let days = number(data, &["my_total_days"]);
    let said = text(data, &["message"]).unwrap_or_else(|| "签到成功".to_owned());
    if let Some(days) = days {
        return format!("{said}（累计签到 {days} 天）");
    }
    match (points, balance) {
        (Some(p), Some(b)) => format!("签到成功，获得 {p} 积分，当前 {b} 积分"),
        (Some(p), None) => format!("签到成功，获得 {p} 积分"),
        (None, Some(b)) => format!("签到成功，当前 {b} 积分"),
        _ => said,
    }
}

pub fn points_view(data: &Value, url: &str) -> Value {
    if text(data, &["status"]).as_deref() != Some("success") {
        return json!({
            "account": null,
            "balance": null,
            "error": text(data, &["message"]).unwrap_or_else(|| "无法读取签到状态".into()),
            "history": [],
            "url": url,
        });
    }
    let stats = field(data, &["stats", "data", "checkin"]).unwrap_or(data);
    let checked = stats.get("checked_today").and_then(Value::as_bool);
    let days = number(stats, &["my_total_days"]);
    let reward = number(stats, &["reward_points"]);
    let status = match checked {
        Some(true) => "今日已签到",
        Some(false) => "今日尚未签到",
        None => "签到状态未知",
    };
    let note = match (days, reward) {
        (Some(d), Some(r)) => format!("{status}，累计 {d} 天，本次预计 {r} 积分"),
        (Some(d), None) => format!("{status}，累计 {d} 天"),
        (None, Some(r)) => format!("{status}，本次预计 {r} 积分"),
        _ => status.to_owned(),
    };
    json!({
        "account": text(stats, &["username", "nickname", "name", "email"]),
        "balance": number(
            stats,
            &["balance", "total_points", "current_points", "points_balance"]
        ),
        "error": note,
        "history": [],
        "url": url,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_whitelisted_paths() {
        assert_eq!(base(Some("jying.top")), "https://jying.top");
        assert_eq!(base(Some("https://evil.test")), "https://www.jying.top");
        let path = search_path("流浪地球 & 2019", Some("movie"));
        assert!(path.starts_with("/api/read/v1/movies/?q="));
        assert!(path.ends_with("&page=1&page_size=20&type=movie"));
        assert_eq!(
            resource_path(123),
            "/api/read/v1/movie/123/resources/?page=1&page_size=50&include_specs=true"
        );
    }

    #[test]
    fn parses_fixture_and_extracts_safe_candidates() {
        let movies: Value =
            serde_json::from_str(include_str!("../tests/fixtures/movies.json")).unwrap();
        let list = parse_movies(&movies);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, 123);

        let resources: Value =
            serde_json::from_str(include_str!("../tests/fixtures/resources.json")).unwrap();
        let items = parse_resources(&resources);
        assert_eq!(items.len(), 4);
        let found = candidate(&list[0], &items[0], 0).unwrap();
        assert_eq!(
            found.title,
            "流浪地球 · 核实 · 第 1 季 · 1–12 集 · 4K 高码率 · 夸克网盘 · 2026-04-01"
        );
        assert_eq!(found.subtitle_tag.as_deref(), Some("zh_cn/internal"));
        assert_eq!(found.share_code, None);
        assert_eq!(found.size_bytes, Some(10 * 1024 * 1024 * 1024));
        let extra: Value =
            serde_json::from_str(found.extra_json.as_deref().unwrap_or("{}")).unwrap();
        assert_eq!(extra["created_date"], "2026-04-01");
        let found115 = candidate(&list[0], &items[1], 1).unwrap();
        assert!(found115.title.contains("S02 E01–E15"));
        assert_eq!(found115.share_code.as_deref(), Some("Example123"));
        let covered = candidate(&list[0], &items[2], 2).unwrap();
        assert!(covered.title.contains("目录 · 第 2 季 · 1–3、5–8 集"));
        assert!(candidate(&list[0], &items[3], 3).is_none());
    }

    #[test]
    fn normalizes_episode_spans() {
        assert_eq!(
            normalize_episode_span("s1e01-s1e15").as_deref(),
            Some("S01 E01–E15")
        );
        assert_eq!(
            normalize_episode_span("S01E01~S01E15").as_deref(),
            Some("S01 E01–E15")
        );
        assert_eq!(
            normalize_episode_span("1x01-1x15").as_deref(),
            Some("S01 E01–E15")
        );
        assert_eq!(normalize_episode_span("nonsense").as_deref(), None);
    }

    #[test]
    fn ranks_candidates_by_requested_season_and_episode() {
        let resources: Value =
            serde_json::from_str(include_str!("../tests/fixtures/resources.json")).unwrap();
        let items = parse_resources(&resources);
        let s2 = resource_score(&items[1], Some(2), Some(10));
        let s1 = resource_score(&items[0], Some(2), Some(10));
        assert!(s2 > s1);
        let s1_5 = resource_score(&items[0], Some(1), Some(5));
        let s1_5_other = resource_score(&items[1], Some(1), Some(5));
        assert!(s1_5 > s1_5_other);
    }

    #[test]
    fn maps_errors_and_checkin() {
        let err = response_error(
            429,
            r#"{"code":"api_key_cooldown","message":"cooling"}"#,
            Some(3600),
        );
        assert_eq!(err.code, "API_KEY_COOLDOWN");
        assert!(err.retryable);
        let err = response_error(401, r#"{"code":"invalid_api_key"}"#, None);
        assert_eq!(err.code, "INVALID_API_KEY");
        assert!(!err.retryable);
        let ok: Value =
            serde_json::from_str(r#"{"status":"success","points":8,"balance":42}"#).unwrap();
        assert_eq!(checkin_summary(&ok), "签到成功，获得 8 积分，当前 42 积分");
        assert_eq!(points_view(&ok, "https://www.jying.top/")["balance"], 42);
        let stats: Value = serde_json::from_str(
            r#"{"status":"success","checked_today":false,"my_total_days":24,"reward_points":5}"#,
        )
        .unwrap();
        assert_eq!(
            points_view(&stats, "https://www.jying.top/")["error"],
            "今日尚未签到，累计 24 天，本次预计 5 积分"
        );
    }
}
