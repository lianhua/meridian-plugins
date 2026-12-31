//! Host-independent parsing, matching and link helpers for 猫寻影视 (mx.agentsicom.com).

use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};
use url::Url;

pub const BASE: &str = "https://mx.agentsicom.com";
/// 每次搜索最多查看的媒体条目数（每部媒体要请求一次资源接口）。
pub const MAX_MEDIA: usize = 3;
/// 单次搜索最多返回的候选数。
pub const MAX_CANDIDATES: usize = 60;
/// 每部媒体最多输出的候选数。
pub const MAX_PER_MEDIA: usize = 40;
/// 公开搜索一次取回的条目数。
pub const SEARCH_LIMIT: u32 = 8;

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

    pub fn bad_response(what: &str) -> Self {
        Self::new(
            "BAD_RESPONSE",
            &format!("猫寻影视{what}返回了无法解析的响应"),
            false,
        )
    }
}

/// 对外的 HTTP 错误描述（由宿主胶水转成 PluginError）。
pub fn http_error(status: u16, what: &str) -> ApiError {
    match status {
        401 | 403 => ApiError::new(
            "AUTH_FAILED",
            &format!("{what}鉴权失败，请在插件设置里检查猫寻影视账号密码"),
            false,
        ),
        429 => ApiError::new(
            "RATE_LIMITED",
            &format!("{what}请求过于频繁，请稍后再试"),
            true,
        ),
        500..=599 => ApiError::new(
            "SITE_UNAVAILABLE",
            &format!("{what}服务暂时不可用（{status}）"),
            true,
        ),
        _ => ApiError::new("SITE_UNAVAILABLE", &format!("{what}返回 {status}"), false),
    }
}

// ---------------------------------------------------------------------------
// JSON models
// ---------------------------------------------------------------------------

fn string_or_number<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Option::<Value>::deserialize(deserializer)?;
    Ok(match value {
        Some(Value::String(s)) => s,
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    })
}

fn opt_u16<'de, D>(deserializer: D) -> Result<Option<u16>, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Option::<Value>::deserialize(deserializer)?;
    Ok(value.and_then(|v| match v {
        Value::Number(n) => n.as_u64().and_then(|n| u16::try_from(n).ok()),
        Value::String(s) => s.trim().parse::<u16>().ok(),
        _ => None,
    }))
}

fn opt_string<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Option::<Value>::deserialize(deserializer)?;
    Ok(match value {
        Some(Value::String(s)) => Some(s),
        Some(Value::Number(n)) => Some(n.to_string()),
        _ => None,
    })
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct MediaItem {
    #[serde(default, deserialize_with = "string_or_number")]
    pub id: String,
    #[serde(default)]
    pub title_zh: String,
    #[serde(default)]
    pub title: String,
    #[serde(default, deserialize_with = "opt_string")]
    pub title_orig: Option<String>,
    #[serde(default, deserialize_with = "opt_string")]
    pub media_type: Option<String>,
    #[serde(default, deserialize_with = "opt_u16")]
    pub release_year: Option<u16>,
}

impl MediaItem {
    /// 优先中文名，其次主标题、原名。
    pub fn display_title(&self) -> String {
        [&self.title_zh, &self.title]
            .into_iter()
            .map(|s| s.trim())
            .find(|s| !s.is_empty())
            .map(str::to_owned)
            .or_else(|| {
                self.title_orig
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
            })
            .unwrap_or_default()
    }

    pub fn titles(&self) -> Vec<&str> {
        [
            Some(self.title_zh.as_str()),
            Some(self.title.as_str()),
            self.title_orig.as_deref(),
        ]
        .into_iter()
        .flatten()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect()
    }
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CloudItem {
    #[serde(default, deserialize_with = "string_or_number")]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default, deserialize_with = "opt_string")]
    pub provider: Option<String>,
    #[serde(default, deserialize_with = "opt_string")]
    pub share_url: Option<String>,
    #[serde(default, deserialize_with = "opt_string")]
    pub access_code: Option<String>,
    #[serde(default, deserialize_with = "opt_string")]
    pub health_state: Option<String>,
    #[serde(default, deserialize_with = "opt_string")]
    pub updated_at: Option<String>,
    #[serde(default, deserialize_with = "opt_string")]
    pub status: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MagnetItem {
    #[serde(default, deserialize_with = "string_or_number")]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default, deserialize_with = "opt_string")]
    pub magnet_uri: Option<String>,
    #[serde(default, deserialize_with = "opt_string")]
    pub updated_at: Option<String>,
    #[serde(default, deserialize_with = "opt_string")]
    pub status: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct ResourceResults {
    #[serde(default)]
    pub cloud: Vec<CloudItem>,
    #[serde(default)]
    pub magnet: Vec<MagnetItem>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct ResourceBody {
    #[serde(default)]
    pub configured: Option<bool>,
    #[serde(default)]
    pub results: Option<ResourceResults>,
}

#[derive(Deserialize, Default)]
struct MediaSearchEnvelope {
    #[serde(default)]
    response: Option<MediaSearchBody>,
}

#[derive(Deserialize, Default)]
struct MediaSearchBody {
    #[serde(default)]
    items: Vec<MediaItem>,
}

#[derive(Deserialize, Default)]
struct ResourceEnvelope {
    #[serde(default)]
    response: Option<ResourceBody>,
}

// ---------------------------------------------------------------------------
// Requests
// ---------------------------------------------------------------------------

pub fn search_path(keyword: &str, limit: u32) -> String {
    format!(
        "/api/v3/plugins/acgn/media/search?q={}&limit={limit}",
        utf8_percent_encode(keyword.trim(), NON_ALPHANUMERIC)
    )
}

/// 媒体 ID 只允许数字，避免拼出意外的路径。
pub fn safe_media_id(raw: &str) -> Option<String> {
    let id = raw.trim();
    (!id.is_empty() && id.len() <= 20 && id.bytes().all(|b| b.is_ascii_digit()))
        .then(|| id.to_owned())
}

pub fn resources_path(media_id: &str, refresh: bool) -> String {
    if refresh {
        format!("/api/v3/plugins/acgn/media/{media_id}/search?refresh=1")
    } else {
        format!("/api/v3/plugins/acgn/media/{media_id}/search")
    }
}

pub fn media_url(media_id: &str) -> String {
    format!("{BASE}/media/{media_id}")
}

/// 从 `/login` 页面里取表单里的 `_csrf`。
pub fn extract_csrf(html: &str) -> Option<String> {
    let marker = "name=\"_csrf\" value=\"";
    let start = html.find(marker)? + marker.len();
    let rest = &html[start..];
    let end = rest.find('"')?;
    let token = &rest[..end];
    (!token.is_empty() && token.len() <= 512 && token.bytes().all(|b| b.is_ascii_graphic()))
        .then(|| token.to_owned())
}

/// 从一条 `Set-Cookie` 里取指定 cookie 的值（不含属性）。
pub fn cookie_value(set_cookie: &str, name: &str) -> Option<String> {
    let first = set_cookie.split(';').next()?.trim();
    let (key, value) = first.split_once('=')?;
    if key.trim() != name {
        return None;
    }
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_owned())
}

pub fn login_form(username: &str, password: &str, csrf: &str) -> String {
    format!(
        "username={}&password={}&_csrf={}",
        utf8_percent_encode(username, NON_ALPHANUMERIC),
        utf8_percent_encode(password, NON_ALPHANUMERIC),
        utf8_percent_encode(csrf, NON_ALPHANUMERIC),
    )
}

/// 宿主不跟随重定向；若站点把登录成功返回成跳转，也当作成功。
pub fn is_login_success(status: u16, body: &str) -> bool {
    if !(200..300).contains(&status) {
        return false;
    }
    let text = body.trim();
    text.is_empty() || text.contains("\"next\"") || text.contains("loggedIn")
}

pub fn is_not_authorised(status: u16, body: &str) -> bool {
    status == 401 || body.contains("not-authorised")
}

// ---------------------------------------------------------------------------
// Parsing
// ---------------------------------------------------------------------------

pub fn parse_media_search(body: &str) -> Result<Vec<MediaItem>, ApiError> {
    let envelope: MediaSearchEnvelope =
        serde_json::from_str(body).map_err(|_| ApiError::bad_response("搜索"))?;
    Ok(envelope.response.map(|b| b.items).unwrap_or_default())
}

pub fn parse_resources(body: &str) -> Result<ResourceBody, ApiError> {
    let envelope: ResourceEnvelope =
        serde_json::from_str(body).map_err(|_| ApiError::bad_response("资源"))?;
    Ok(envelope.response.unwrap_or_default())
}

// ---------------------------------------------------------------------------
// Matching
// ---------------------------------------------------------------------------

/// 小写化并去掉空白与常见标点，便于比较片名。
fn normalize(raw: &str) -> String {
    raw.chars()
        .filter(|c| {
            !c.is_whitespace()
                && !matches!(
                    c,
                    '·' | ':'
                        | '：'
                        | '-'
                        | '_'
                        | '!'
                        | '！'
                        | '?'
                        | '？'
                        | '\''
                        | '"'
                        | '“'
                        | '”'
                        | '《'
                        | '》'
                        | '（'
                        | '）'
                        | '('
                        | ')'
                        | '['
                        | ']'
                        | '【'
                        | '】'
                        | '•'
                        | '、'
                        | ','
                        | '，'
                        | '.'
                        | '。'
                )
        })
        .flat_map(char::to_lowercase)
        .collect()
}

fn media_score(item: &MediaItem, keyword: &str, kind: Option<&str>) -> i32 {
    if let Some(kind) = kind
        && item.media_type.as_deref() != Some(kind)
    {
        return 0;
    }
    let mut best = 0;
    for title in item.titles() {
        let title = normalize(title);
        if title.is_empty() {
            continue;
        }
        let score = if title == keyword {
            120
        } else if title.contains(keyword) {
            70
        } else if keyword.contains(title.as_str()) && title.chars().count() >= 2 {
            50
        } else {
            0
        };
        best = best.max(score);
    }
    if best == 0 {
        return 0;
    }
    if item.release_year.is_some() {
        best += 1;
    }
    best
}

fn rank(items: &[MediaItem], keyword: &str, kind: Option<&str>) -> Vec<MediaItem> {
    let mut scored: Vec<(i32, MediaItem)> = items
        .iter()
        .filter_map(|item| {
            let score = media_score(item, keyword, kind);
            (score > 0).then(|| (score, item.clone()))
        })
        .collect();
    scored.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| {
                b.1.release_year
                    .unwrap_or(0)
                    .cmp(&a.1.release_year.unwrap_or(0))
            })
            .then_with(|| a.1.id.cmp(&b.1.id))
    });
    // 只留下与最佳匹配同档的条目，避免为“续集 / 纪录片”等弱匹配浪费资源请求。
    let top = scored.first().map(|(score, _)| *score).unwrap_or(0);
    scored
        .into_iter()
        .filter(|(score, _)| *score >= top - 30)
        .map(|(_, item)| item)
        .collect()
}

/// 按片名匹配度排序候选媒体；指定了类型时优先只保留该类型，若一条都没有则退回全部。
pub fn rank_media(items: Vec<MediaItem>, keyword: &str, kind: Option<&str>) -> Vec<MediaItem> {
    let keyword = normalize(keyword);
    if keyword.is_empty() {
        return Vec::new();
    }
    if let Some(kind) = kind {
        let matched = rank(&items, &keyword, Some(kind));
        if !matched.is_empty() {
            return matched;
        }
    }
    rank(&items, &keyword, None)
}

// ---------------------------------------------------------------------------
// Link helpers
// ---------------------------------------------------------------------------

fn is_http_url(raw: &str) -> bool {
    let raw = raw.trim();
    if raw.len() > 2048 || raw.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return false;
    }
    Url::parse(raw).is_ok_and(|u| u.scheme() == "https" && u.has_host())
}

/// 115 分享链接里的分享码（`/s/{code}`），仅识别 115 的域名。
pub fn share_code_115(url: &str) -> Option<String> {
    let parsed = Url::parse(url).ok()?;
    let host = parsed.host_str()?.to_ascii_lowercase();
    let known = ["115.com", "115cdn.com", "anxia.com"]
        .iter()
        .any(|h| host == *h || host.ends_with(&format!(".{h}")));
    if !known {
        return None;
    }
    let segments: Vec<&str> = parsed.path_segments()?.filter(|s| !s.is_empty()).collect();
    let code = segments.last()?.split('-').next()?;
    ((6..=32).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_alphanumeric()))
        .then(|| code.to_ascii_lowercase())
}

/// 站点有时把提取码单独给出；链接里没有 `pwd`/`password` 时补上。
pub fn with_access_code(url: &str, provider: &str, access_code: Option<&str>) -> String {
    let Some(code) = access_code.map(str::trim).filter(|c| !c.is_empty()) else {
        return url.trim().to_owned();
    };
    let Ok(mut parsed) = Url::parse(url.trim()) else {
        return url.trim().to_owned();
    };
    if parsed
        .query_pairs()
        .any(|(k, _)| matches!(k.as_ref(), "pwd" | "password"))
    {
        return url.trim().to_owned();
    }
    let key = if provider == "115" { "password" } else { "pwd" };
    parsed.query_pairs_mut().append_pair(key, code);
    parsed.into()
}

pub fn info_hash(magnet: &str) -> Option<String> {
    let lower = magnet.to_ascii_lowercase();
    let start = lower.find("urn:btih:")? + "urn:btih:".len();
    let hash: String = lower[start..]
        .chars()
        .take_while(|c| c.is_ascii_hexdigit())
        .collect();
    (hash.len() == 40).then_some(hash)
}

fn valid_published(raw: Option<&str>) -> Option<String> {
    let value = raw?.trim();
    if value.is_empty() || value.starts_with("0001-01-01") {
        return None;
    }
    let bytes = value.as_bytes();
    let shaped = bytes.len() >= 19
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && matches!(bytes[10], b'T' | b' ')
        && bytes[13] == b':'
        && bytes[16] == b':';
    shaped.then(|| value.to_owned())
}

// ---------------------------------------------------------------------------
// Title parsing
// ---------------------------------------------------------------------------

pub fn clean_title(raw: &str) -> String {
    let cleaned: String = raw.chars().filter(|c| !c.is_control()).collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed
        .chars()
        .take(200)
        .collect::<String>()
        .trim()
        .to_owned()
}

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

pub fn subtitle(title: &str) -> Option<String> {
    const LABELS: [(&str, &str); 14] = [
        ("中英特效字幕", "中英特效字幕"),
        ("中英双语字幕", "中英字幕"),
        ("中英双字", "中英字幕"),
        ("中英字幕", "中英字幕"),
        ("中英双语", "中英字幕"),
        ("简繁字幕", "简繁字幕"),
        ("简繁双字", "简繁字幕"),
        ("简繁内封", "简繁字幕"),
        ("双语字幕", "双语字幕"),
        ("中文字幕", "中文字幕"),
        ("内封字幕", "内封字幕"),
        ("内嵌字幕", "内嵌字幕"),
        ("国语字幕", "国语字幕"),
        ("中字", "中文字幕"),
    ];
    let lower = title.to_lowercase();
    LABELS
        .iter()
        .find(|(needle, _)| lower.contains(needle))
        .map(|(_, label)| (*label).to_owned())
}

/// 从资源标题里读体积（如 `105.86GB`、`[10G]`、`13.98 GB`），取最大的一个合理值。
pub fn size_from_title(title: &str) -> Option<u64> {
    let bytes = title.as_bytes();
    let mut best: Option<u64> = None;
    let mut i = 0;
    while i < bytes.len() {
        let prev_ok = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
        if bytes[i].is_ascii_digit() && prev_ok {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
                i += 1;
            }
            let number = &title[start..i];
            let mut j = i;
            while j < bytes.len() && bytes[j] == b' ' {
                j += 1;
            }
            let unit_start = j;
            while j < bytes.len() && bytes[j].is_ascii_alphabetic() {
                j += 1;
            }
            let unit = title[unit_start..j].to_ascii_uppercase();
            let factor = match unit.as_str() {
                "TB" | "TIB" | "T" => Some(1024u64 * 1024 * 1024 * 1024),
                "GB" | "GIB" | "G" => Some(1024 * 1024 * 1024),
                "MB" | "MIB" | "M" => Some(1024 * 1024),
                _ => None,
            };
            if let Some(factor) = factor
                && let Ok(value) = number.parse::<f64>()
                && value > 0.0
                && value < 1_000_000.0
            {
                let size = (value * factor as f64) as u64;
                best = Some(best.map_or(size, |current| current.max(size)));
            }
            i = j;
        } else {
            i += 1;
        }
    }
    best
}

// ---------------------------------------------------------------------------
// Candidates
// ---------------------------------------------------------------------------

pub struct Candidate {
    pub id: String,
    pub title: String,
    pub size_bytes: Option<u64>,
    pub resolution: Option<String>,
    pub source_tag: Option<String>,
    pub subtitle_tag: Option<String>,
    pub link: String,
    pub share_code: Option<String>,
    pub extra_json: String,
}

pub fn provider_label(provider: &str) -> String {
    match provider {
        "115" => "115".into(),
        "quark" => "夸克".into(),
        "baidu" => "百度".into(),
        "xunlei" => "迅雷".into(),
        "aliyun" => "阿里云盘".into(),
        "123" => "123云盘".into(),
        "uc" => "UC".into(),
        "mobile" => "移动云盘".into(),
        "tianyi" => "天翼云盘".into(),
        "magnet" => "磁力".into(),
        "" => "网盘".into(),
        other => other.to_ascii_uppercase(),
    }
}

fn provider_rank(provider: &str) -> i32 {
    match provider {
        "115" => 1000,
        "magnet" => 900,
        "quark" => 500,
        "aliyun" => 480,
        "baidu" => 450,
        "xunlei" => 430,
        "123" => 400,
        _ => 300,
    }
}

fn health_bonus(health: Option<&str>) -> i32 {
    match health {
        Some("alive") => 100,
        Some("dead") => -1000,
        _ => 0,
    }
}

fn title_bonus(title: &str) -> i32 {
    let mut bonus = 0;
    match resolution(title).as_deref() {
        Some("4K") => bonus += 20,
        Some("1080P") => bonus += 10,
        _ => {}
    }
    if let Some(size) = size_from_title(title) {
        bonus += (size / (1024 * 1024 * 1024)).min(30) as i32;
    }
    if subtitle(title).is_some() {
        bonus += 5;
    }
    bonus
}

fn cloud_candidate(
    media: &MediaItem,
    item: &CloudItem,
    include_all_providers: bool,
) -> Option<(i32, Candidate)> {
    let provider = item
        .provider
        .as_deref()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if provider != "115" && !include_all_providers {
        return None;
    }
    if let Some(status) = item.status.as_deref()
        && !status.is_empty()
        && !status.eq_ignore_ascii_case("normal")
    {
        return None;
    }
    if item
        .health_state
        .as_deref()
        .is_some_and(|h| h.eq_ignore_ascii_case("dead"))
    {
        return None;
    }
    let raw_url = item.share_url.as_deref()?.trim();
    if !is_http_url(raw_url) {
        return None;
    }
    let link = with_access_code(raw_url, &provider, item.access_code.as_deref());
    let title = clean_title(&item.title);
    if title.is_empty() {
        return None;
    }
    let share_code = if provider == "115" {
        share_code_115(&link)
    } else {
        None
    };
    let mut extra = json!({
        "provider": provider,
        "provider_label": provider_label(&provider),
        "media_id": media.id,
        "media_title": media.display_title(),
        "url": media_url(&media.id),
        "health": item.health_state,
    });
    if let Some(code) = item
        .access_code
        .as_deref()
        .map(str::trim)
        .filter(|c| !c.is_empty())
    {
        extra["access_code"] = json!(code);
    }
    if let Some(published) = valid_published(item.updated_at.as_deref()) {
        extra["published"] = json!(published);
    }
    let score =
        provider_rank(&provider) + health_bonus(item.health_state.as_deref()) + title_bonus(&title);
    Some((
        score,
        Candidate {
            id: format!("mx:{}:c:{}", media.id, item.id),
            title: title.clone(),
            size_bytes: size_from_title(&title),
            resolution: resolution(&title),
            source_tag: Some(format!("猫寻·{}", provider_label(&provider))),
            subtitle_tag: subtitle(&title),
            link,
            share_code,
            extra_json: extra.to_string(),
        },
    ))
}

fn magnet_candidate(media: &MediaItem, item: &MagnetItem) -> Option<(i32, Candidate)> {
    if let Some(status) = item.status.as_deref()
        && !status.is_empty()
        && !status.eq_ignore_ascii_case("normal")
    {
        return None;
    }
    let link = item.magnet_uri.as_deref()?.trim();
    if !link.starts_with("magnet:?")
        || link.len() > 4096
        || link.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return None;
    }
    let title = clean_title(&item.title);
    if title.is_empty() {
        return None;
    }
    let mut extra = json!({
        "provider": "magnet",
        "provider_label": "磁力",
        "media_id": media.id,
        "media_title": media.display_title(),
        "url": media_url(&media.id),
    });
    if let Some(hash) = info_hash(link) {
        extra["info_hash"] = json!(hash);
    }
    if let Some(published) = valid_published(item.updated_at.as_deref()) {
        extra["published"] = json!(published);
    }
    let score = provider_rank("magnet") + title_bonus(&title);
    Some((
        score,
        Candidate {
            id: format!("mx:{}:m:{}", media.id, item.id),
            title: title.clone(),
            size_bytes: size_from_title(&title),
            resolution: resolution(&title),
            source_tag: Some("猫寻·磁力".into()),
            subtitle_tag: subtitle(&title),
            link: link.to_owned(),
            share_code: None,
            extra_json: extra.to_string(),
        },
    ))
}

/// 把一部媒体的资源整理成候选：115 与磁力在前，其余网盘按站点给出的健康状态与体积排序。
pub fn candidates(
    media: &MediaItem,
    results: &ResourceResults,
    include_all_providers: bool,
) -> Vec<Candidate> {
    let mut scored: Vec<(i32, Candidate)> = Vec::new();
    for item in &results.cloud {
        if let Some(candidate) = cloud_candidate(media, item, include_all_providers) {
            scored.push(candidate);
        }
    }
    for item in &results.magnet {
        if let Some(candidate) = magnet_candidate(media, item) {
            scored.push(candidate);
        }
    }
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.id.cmp(&b.1.id)));
    scored
        .into_iter()
        .take(MAX_PER_MEDIA)
        .map(|(_, candidate)| candidate)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn media_fixture() -> Vec<MediaItem> {
        parse_media_search(include_str!("../tests/fixtures/media_search.json")).unwrap()
    }

    fn resources_fixture() -> ResourceBody {
        parse_resources(include_str!("../tests/fixtures/media_resources.json")).unwrap()
    }

    #[test]
    fn parses_media_search_and_ranks_exact_title_first() {
        let items = media_fixture();
        assert_eq!(items.len(), 4);
        let ranked = rank_media(items.clone(), "星际穿越", None);
        assert_eq!(ranked.len(), 1);
        assert_eq!(ranked[0].id, "99");
        assert_eq!(ranked[0].display_title(), "星际穿越");
        // 原名也能匹配到同一部
        let ranked = rank_media(items.clone(), "Interstellar", None);
        assert_eq!(ranked[0].id, "99");
        // 类型过滤生效
        let only_tv = rank_media(items.clone(), "星际穿越", Some("tv"));
        // 没有 tv 条目时退回全部
        assert_eq!(only_tv[0].id, "99");
        // 不相关关键词没有结果
        assert!(rank_media(items, "完全不相干的片名", None).is_empty());
    }

    #[test]
    fn ranks_title_suffixes_below_exact_matches() {
        let items: Vec<MediaItem> = ["沙丘3", "沙丘", "沙丘：预言", "沙丘2"]
            .iter()
            .enumerate()
            .map(|(i, title)| MediaItem {
                id: (100 + i).to_string(),
                title_zh: (*title).into(),
                title: (*title).into(),
                media_type: Some(
                    if *title == "沙丘：预言" {
                        "tv"
                    } else {
                        "movie"
                    }
                    .into(),
                ),
                release_year: Some(2021),
                ..Default::default()
            })
            .collect();
        let ranked = rank_media(items.clone(), "沙丘", None);
        assert_eq!(ranked.len(), 1);
        assert_eq!(ranked[0].title_zh, "沙丘");
        let movies = rank_media(items, "沙丘", Some("movie"));
        assert_eq!(movies.len(), 1);
        assert!(
            movies
                .iter()
                .all(|m| m.media_type.as_deref() == Some("movie"))
        );
    }

    #[test]
    fn builds_candidates_with_115_and_magnets_by_default() {
        let items = media_fixture();
        let media = &items[0];
        let body = resources_fixture();
        let results = body.results.unwrap_or_default();
        let out = candidates(media, &results, false);
        // 1 条 115 + 3 条磁力，其他网盘默认不显示
        assert_eq!(out.len(), 4);
        let first = &out[0];
        assert_eq!(first.source_tag.as_deref(), Some("猫寻·115"));
        assert!(first.title.contains("星际穿越"));
        assert_eq!(first.subtitle_tag.as_deref(), Some("中英特效字幕"));
        assert_eq!(first.share_code.as_deref(), Some("swh9ydz3h88"));
        assert_eq!(first.link, "https://115cdn.com/s/swh9ydz3h88?password=LGNB");
        assert_eq!(first.resolution.as_deref(), Some("4K"));
        assert_eq!(
            first.size_bytes,
            Some((105.86 * 1024.0 * 1024.0 * 1024.0) as u64)
        );
        let magnet = out
            .iter()
            .find(|c| c.source_tag.as_deref() == Some("猫寻·磁力"))
            .unwrap();
        assert!(magnet.link.starts_with("magnet:?xt=urn:btih:"));
        let extra: Value = serde_json::from_str(&magnet.extra_json).unwrap();
        assert_eq!(
            extra["info_hash"],
            "406e99711f75cd25d1f7c9bcbec270e7cca3d447"
        );
    }

    #[test]
    fn includes_other_providers_when_requested() {
        let items = media_fixture();
        let media = &items[0];
        let results = resources_fixture().results.unwrap_or_default();
        let out = candidates(media, &results, true);
        assert_eq!(out.len(), 11);
        let quark = out
            .iter()
            .find(|c| c.source_tag.as_deref() == Some("猫寻·夸克"))
            .unwrap();
        // 夸克链接原本没有 pwd，提取码被补进链接
        assert_eq!(quark.link, "https://pan.quark.cn/s/46c97b62ba21?pwd=74sb");
        assert_eq!(quark.share_code, None);
        let xunlei = out
            .iter()
            .find(|c| c.link.starts_with("https://pan.xunlei.com/s/VP1ja0"))
            .unwrap();
        // 已有 pwd 的链接不重复追加
        assert_eq!(
            xunlei.link,
            "https://pan.xunlei.com/s/VP1ja0Zd5DK608eiBW6HbPWrA1?pwd=r5p4&"
        );
        // 115 与磁力排在前面
        assert!(out[..4].iter().all(|c| matches!(
            c.source_tag.as_deref(),
            Some("猫寻·115") | Some("猫寻·磁力")
        )));
    }

    #[test]
    fn drops_dead_links_and_bad_status() {
        let media = MediaItem {
            id: "1".into(),
            title_zh: "测试".into(),
            ..Default::default()
        };
        let results = ResourceResults {
            cloud: vec![
                CloudItem {
                    id: "a".into(),
                    title: "测试 1080p".into(),
                    provider: Some("115".into()),
                    share_url: Some("https://115cdn.com/s/swtest12345".into()),
                    health_state: Some("dead".into()),
                    ..Default::default()
                },
                CloudItem {
                    id: "b".into(),
                    title: "测试 1080p".into(),
                    provider: Some("115".into()),
                    share_url: Some("https://115cdn.com/s/swtest12345".into()),
                    status: Some("hidden".into()),
                    ..Default::default()
                },
                CloudItem {
                    id: "c".into(),
                    title: "测试 1080p".into(),
                    provider: Some("115".into()),
                    share_url: Some("javascript:alert(1)".into()),
                    ..Default::default()
                },
            ],
            magnet: vec![MagnetItem {
                id: "d".into(),
                title: "测试 720p".into(),
                magnet_uri: Some(
                    "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567".into(),
                ),
                ..Default::default()
            }],
        };
        let out = candidates(&media, &results, true);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].source_tag.as_deref(), Some("猫寻·磁力"));
    }

    #[test]
    fn parses_csrf_cookie_and_form() {
        let html = r#"<form><input type="hidden" name="_csrf" value="abc123DEF" /></form>"#;
        assert_eq!(extract_csrf(html).as_deref(), Some("abc123DEF"));
        assert_eq!(extract_csrf("<form></form>"), None);
        assert_eq!(
            cookie_value(
                "express.sid=s%3Aabc.def; Path=/; HttpOnly; Secure; SameSite=Lax",
                "express.sid"
            )
            .as_deref(),
            Some("s%3Aabc.def")
        );
        assert_eq!(cookie_value("other=1; Path=/", "express.sid"), None);
        let form = login_form("hua", "p@ss word&1", "tok");
        assert_eq!(form, "username=hua&password=p%40ss%20word%261&_csrf=tok");
        assert!(is_login_success(200, r#"{"next":"/"}"#));
        assert!(!is_login_success(
            403,
            "[[error:invalid-login-credentials]]"
        ));
        assert!(is_not_authorised(
            401,
            r#"{"status":{"code":"not-authorised"}}"#
        ));
    }

    #[test]
    fn parses_title_details() {
        assert_eq!(
            size_from_title(
                "星际穿越 (2014) [4K-REMUX][105.86GB][Interstellar.2014.UHD.Bluray.REMUX.2160p]"
            ),
            Some((105.86 * 1024.0 * 1024.0 * 1024.0) as u64)
        );
        assert_eq!(
            size_from_title("星际穿越[中英特效字幕]Interstellar.2014.IMAX.BD1080P[10G]"),
            Some(10 * 1024 * 1024 * 1024)
        );
        assert_eq!(size_from_title("DDP5.1.Atmos.H264"), None);
        assert_eq!(
            resolution("Interstellar 2160p DV HDR").as_deref(),
            Some("4K")
        );
        assert_eq!(resolution("BD1080P").as_deref(), Some("1080P"));
        assert_eq!(resolution("无标注").as_deref(), None);
        assert_eq!(
            subtitle("中英特效字幕 官方中文字幕").as_deref(),
            Some("中英特效字幕")
        );
        assert_eq!(subtitle("国粤双语中字").as_deref(), Some("中文字幕"));
        assert_eq!(subtitle("纯英语").as_deref(), None);
    }

    #[test]
    fn extracts_115_share_codes() {
        assert_eq!(
            share_code_115("https://115cdn.com/s/swh9ydz3h88?password=LGNB").as_deref(),
            Some("swh9ydz3h88")
        );
        assert_eq!(
            share_code_115("https://115.com/s/sw3abcd12x?password=ab12").as_deref(),
            Some("sw3abcd12x")
        );
        assert_eq!(share_code_115("https://pan.quark.cn/s/46c97b62ba21"), None);
        assert_eq!(
            with_access_code("https://pan.quark.cn/s/46c97b62ba21", "quark", Some("74sb")),
            "https://pan.quark.cn/s/46c97b62ba21?pwd=74sb"
        );
        assert_eq!(
            with_access_code("https://115cdn.com/s/swh9ydz3h88", "115", Some("LGNB")),
            "https://115cdn.com/s/swh9ydz3h88?password=LGNB"
        );
    }

    #[test]
    fn validates_paths_and_ids() {
        assert_eq!(BASE, "https://mx.agentsicom.com");
        assert_eq!(SEARCH_LIMIT, 8);
        assert_eq!(MAX_MEDIA, 3);
        assert_eq!(MAX_CANDIDATES, 60);
        assert_eq!(media_url("99"), "https://mx.agentsicom.com/media/99");
        assert_eq!(safe_media_id("99").as_deref(), Some("99"));
        assert_eq!(safe_media_id("../x"), None);
        assert_eq!(
            search_path("星际穿越", 8),
            "/api/v3/plugins/acgn/media/search?q=%E6%98%9F%E9%99%85%E7%A9%BF%E8%B6%8A&limit=8"
        );
        assert_eq!(
            resources_path("99", false),
            "/api/v3/plugins/acgn/media/99/search"
        );
        assert_eq!(
            resources_path("99", true),
            "/api/v3/plugins/acgn/media/99/search?refresh=1"
        );
        let auth = http_error(401, "猫寻影视资源接口");
        assert_eq!(auth.code, "AUTH_FAILED");
        assert!(!auth.retryable);
        assert!(http_error(503, "猫寻影视资源接口").retryable);
        assert_eq!(http_error(429, "猫寻影视资源接口").code, "RATE_LIMITED");
        let body = resources_fixture();
        assert_eq!(body.configured, Some(true));
    }
}
