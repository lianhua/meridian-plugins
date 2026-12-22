#[cfg(any(test, target_arch = "wasm32"))]
mod matching;

#[cfg(target_arch = "wasm32")]
mod guest {
    wit_bindgen::generate!({ world: "subtitle-danmaku-plugin", path: "../../wit" });

    use super::matching::{self, Candidate};
    use exports::meridian::plugin::subtitle_danmaku::Guest;
    use exports::meridian::plugin::ui_actions::Guest as UiGuest;
    use meridian::plugin::{
        host_config, host_http, host_secrets,
        types::{
            DanmakuItem, DanmakuQuery, DanmakuSource, HttpRequest, MediaIdentity, PluginError,
            SubtitleItem,
        },
    };
    use serde_json::Value;
    use std::io::Read;

    struct SubtitleMatch;

    fn fail(message: &str) -> PluginError {
        PluginError {
            code: "SUBTITLE_MATCH_UNAVAILABLE".into(),
            message: message.into(),
            retryable: true,
        }
    }

    fn get(url: &str) -> Result<Vec<u8>, PluginError> {
        let res = host_http::send(&HttpRequest {
            method: "GET".into(),
            url: url.into(),
            headers: vec![("User-Agent".into(), "TemporaryUserAgent".into())],
            body: None,
            timeout_ms: Some(12_000),
        })
        .map_err(|e| fail(&format!("字幕源请求失败：{}", e.message)))?;
        if res.status != 200 {
            return Err(fail(&format!("字幕源返回 HTTP {}", res.status)));
        }
        Ok(res.body)
    }

    const UA: &str = "MeridianSubtitleMatch v0.2.1";

    fn api_error(context: &str, status: u16) -> PluginError {
        let hint = match status {
            401 | 403 => "API Key 无效或未填对",
            301 | 302 | 307 | 308 => "接口地址被重定向（插件问题，不是 Key 的问题）",
            429 => "请求太频繁或今日额度用完，稍后再试",
            _ => "OpenSubtitles 服务异常，稍后再试",
        };
        fail(&format!("{context}返回 HTTP {status}（{hint}）"))
    }

    fn secret(name: &str) -> Option<String> {
        host_secrets::get_secret(name)
            .ok()
            .flatten()
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty())
    }

    fn request(
        method: &str,
        url: &str,
        headers: Vec<(String, String)>,
        body: Option<Vec<u8>>,
    ) -> Result<(u16, Vec<u8>), PluginError> {
        let res = host_http::send(&HttpRequest {
            method: method.into(),
            url: url.into(),
            headers,
            body,
            timeout_ms: Some(12_000),
        })
        .map_err(|e| fail(&format!("字幕源请求失败：{}", e.message)))?;
        Ok((res.status, res.body))
    }

    fn api_headers(api_key: &str, token: Option<&str>) -> Vec<(String, String)> {
        let mut h = vec![
            ("Api-Key".into(), api_key.into()),
            ("User-Agent".into(), UA.into()),
            ("Accept".into(), "application/json".into()),
            ("Content-Type".into(), "application/json".into()),
        ];
        if let Some(t) = token {
            h.push(("Authorization".into(), format!("Bearer {t}")));
        }
        h
    }

    /// New REST API (api.opensubtitles.com): Api-Key alone is enough to search.
    /// lang is the legacy code (chi/zht); mapped to zh-CN/zh-TW here.
    fn search_language_new(
        api_key: &str,
        query: &str,
        year: Option<u16>,
        season: Option<u32>,
        episode: Option<u32>,
        lang: &str,
    ) -> Result<Vec<Candidate>, PluginError> {
        let api_lang = if lang == "zht" { "zh-tw" } else { "zh-cn" };
        // api.opensubtitles.com 301-redirects non-canonical URLs (params
        // must be sorted alphabetically, values lowercased, spaces as +)
        // and the host HTTP client does not follow redirects.
        let mut params: Vec<(String, String)> = vec![
            ("languages".into(), api_lang.into()),
            ("order_by".into(), "download_count".into()),
            ("order_direction".into(), "desc".into()),
            ("query".into(), matching::encode_canonical(query)),
        ];
        if let Some(y) = year {
            params.push(("year".into(), y.to_string()));
        }
        if let (Some(sn), Some(ep)) = (season, episode) {
            params.push(("episode_number".into(), ep.to_string()));
            params.push(("season_number".into(), sn.to_string()));
            params.push(("type".into(), "episode".into()));
        }
        params.sort();
        let qs = params
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("&");
        let url = format!("https://api.opensubtitles.com/api/v1/subtitles?{qs}");
        let (status, body) = request("GET", &url, api_headers(api_key, None), None)?;
        if status != 200 {
            return Err(api_error("OpenSubtitles 新接口", status));
        }
        let root: Value = serde_json::from_slice(&body).unwrap_or_default();
        let rows = root
            .get("data")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        Ok(rows
            .iter()
            .filter_map(|r| {
                let a = r.get("attributes")?;
                let file = a.get("files")?.as_array()?.first()?;
                let file_id = file.get("file_id")?.as_u64()?;
                let file_name = file
                    .get("file_name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let format = file_name
                    .rsplit('.')
                    .next()
                    .filter(|e| e.len() <= 4)
                    .unwrap_or("srt")
                    .to_string();
                Some(Candidate {
                    id: file_id.to_string(),
                    release_name: a
                        .get("release")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .trim()
                        .to_string(),
                    file_name,
                    language: lang.to_string(),
                    format,
                    downloads: a.get("download_count").and_then(Value::as_u64).unwrap_or(0),
                    rating: a.get("ratings").and_then(Value::as_f64).unwrap_or(0.0) as f32,
                    download_url: format!("osfile:{file_id}"),
                })
            })
            .collect())
    }

    fn search_language(query: &str, lang: &str) -> Result<Vec<Candidate>, PluginError> {
        let url = format!(
            "https://rest.opensubtitles.org/search/query-{}/sublanguageid-{}",
            matching::encode_query(query),
            lang
        );
        let body = get(&url)?;
        let rows: Vec<Value> = serde_json::from_slice(&body).unwrap_or_default();
        Ok(rows
            .iter()
            .filter_map(|r| {
                let download_url = r.get("SubDownloadLink")?.as_str()?.to_string();
                Some(Candidate {
                    id: r
                        .get("IDSubtitleFile")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    release_name: r
                        .get("MovieReleaseName")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .trim()
                        .to_string(),
                    file_name: r
                        .get("SubFileName")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    language: lang.to_string(),
                    format: r
                        .get("SubFormat")
                        .and_then(Value::as_str)
                        .unwrap_or("srt")
                        .to_string(),
                    downloads: r
                        .get("SubDownloadsCnt")
                        .and_then(Value::as_str)
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(0),
                    rating: r
                        .get("SubRating")
                        .and_then(Value::as_str)
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(0.0),
                    download_url,
                })
            })
            .collect())
    }

    impl Guest for SubtitleMatch {
        fn search_subtitles(
            media: MediaIdentity,
            filename: String,
        ) -> Result<Vec<SubtitleItem>, PluginError> {
            let settings: Value =
                serde_json::from_str(&host_config::get_config()).unwrap_or_default();
            let limit = settings
                .get("max_items")
                .and_then(Value::as_u64)
                .unwrap_or(20)
                .clamp(1, 50) as usize;
            let language = settings
                .get("language")
                .and_then(Value::as_str)
                .unwrap_or("chi");
            let langs: &[&str] = match language {
                "zht" => &["zht"],
                "both" => &["chi", "zht"],
                _ => &["chi"],
            };

            let file = matching::parse_release(&filename);
            let base_title = media
                .original_title
                .clone()
                .filter(|t| !t.trim().is_empty())
                .unwrap_or_else(|| media.title.clone());
            let mut query = base_title;
            if let Some(year) = media.year.or(file.year) {
                query = format!("{query} {year}");
            }
            if let (Some(s), Some(e)) = (file.season, file.episode) {
                query = format!("{query} S{s:02}E{e:02}");
            }

            let api_key = secret("api_key");
            // New API takes year/season/episode as params; legacy bakes them into query.
            let title_query = media
                .original_title
                .clone()
                .filter(|t| !t.trim().is_empty())
                .unwrap_or_else(|| media.title.clone());
            let mut cands = Vec::new();
            let mut last_err = None;
            for lang in langs {
                let result = match &api_key {
                    Some(key) => search_language_new(
                        key,
                        &title_query,
                        media.year.or(file.year),
                        file.season,
                        file.episode,
                        lang,
                    )
                    .or_else(|_| search_language(&query, lang)),
                    None => search_language(&query, lang),
                };
                match result {
                    Ok(mut found) => cands.append(&mut found),
                    Err(e) => last_err = Some(e),
                }
            }
            if cands.is_empty() {
                if let Some(e) = last_err {
                    return Err(e);
                }
                return Ok(Vec::new());
            }

            Ok(matching::rank(&file, cands, limit)
                .into_iter()
                .map(|(c, score, tags)| {
                    let label = if c.release_name.is_empty() {
                        c.file_name.clone()
                    } else {
                        c.release_name.clone()
                    };
                    let title = if tags.is_empty() {
                        format!("{label}（下载 {}）", c.downloads)
                    } else {
                        format!("[{}] {label}（下载 {}）", tags.join("·"), c.downloads)
                    };
                    SubtitleItem {
                        id: c.id,
                        title,
                        language: if c.language == "zht" {
                            "zh-Hant".into()
                        } else {
                            "zh-Hans".into()
                        },
                        format: c.format,
                        score,
                        download_token: c.download_url,
                    }
                })
                .collect())
        }

        fn download_subtitle(download_token: String) -> Result<Vec<u8>, PluginError> {
            // New API: token is osfile:<file_id>; exchange for a temporary link.
            // Api-Key alone allows 5 downloads/IP/24h; with username+password
            // login the free account quota is 20/day.
            let url = if let Some(file_id) = download_token.strip_prefix("osfile:") {
                let api_key = secret("api_key")
                    .ok_or_else(|| fail("新接口字幕需要先在插件设置里填 OpenSubtitles API Key"))?;
                let settings: Value =
                    serde_json::from_str(&host_config::get_config()).unwrap_or_default();
                let username = settings
                    .get("username")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|u| !u.is_empty());
                let token = match (username, secret("password")) {
                    (Some(user), Some(pass)) => {
                        let payload = serde_json::json!({"username": user, "password": pass});
                        let (status, body) = request(
                            "POST",
                            "https://api.opensubtitles.com/api/v1/login",
                            api_headers(&api_key, None),
                            Some(payload.to_string().into_bytes()),
                        )?;
                        if status != 200 {
                            return Err(api_error("OpenSubtitles 登录", status));
                        }
                        let root: Value = serde_json::from_slice(&body).unwrap_or_default();
                        root.get("token").and_then(Value::as_str).map(str::to_owned)
                    }
                    _ => None,
                };
                let file_id: u64 = file_id.parse().map_err(|_| fail("字幕 file_id 无效"))?;
                let payload = serde_json::json!({"file_id": file_id});
                let (status, body) = request(
                    "POST",
                    "https://api.opensubtitles.com/api/v1/download",
                    api_headers(&api_key, token.as_deref()),
                    Some(payload.to_string().into_bytes()),
                )?;
                if status != 200 {
                    return Err(api_error("OpenSubtitles 下载请求", status));
                }
                let root: Value = serde_json::from_slice(&body).unwrap_or_default();
                root.get("link")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .ok_or_else(|| fail("OpenSubtitles 未返回下载链接"))?
            } else {
                download_token.clone()
            };
            if !(url.starts_with("https://dl.opensubtitles.org/")
                || url.starts_with("https://dl.opensubtitles.com/"))
            {
                return Err(fail("未知的字幕下载地址"));
            }
            let body = get(&url)?;
            // OpenSubtitles serves gzip-compressed subtitle files.
            if body.starts_with(&[0x1f, 0x8b]) {
                let mut out = Vec::new();
                flate2::read::GzDecoder::new(&body[..])
                    .read_to_end(&mut out)
                    .map_err(|_| fail("字幕解压失败"))?;
                Ok(out)
            } else {
                Ok(body)
            }
        }

        fn match_danmaku(_query: DanmakuQuery) -> Result<Vec<DanmakuSource>, PluginError> {
            Ok(Vec::new())
        }

        fn fetch_danmaku(
            _source: DanmakuSource,
            _start_ms: u64,
            _end_ms: u64,
        ) -> Result<Vec<DanmakuItem>, PluginError> {
            Ok(Vec::new())
        }
    }

    impl UiGuest for SubtitleMatch {
        fn handle_action(action_id: String, _payload_json: String) -> Result<String, PluginError> {
            if action_id != "test" {
                return Err(fail("未知操作"));
            }
            if let Some(key) = secret("api_key") {
                let found = search_language_new(&key, "the matrix", Some(1999), None, None, "chi")?;
                return Ok(format!(
                    "新接口连接正常（API Key 有效），返回 {} 条示例字幕。下载额度：填了用户名密码走免费账号 20 次/天，没填只有 5 次/天。",
                    found.len()
                ));
            }
            let found = search_language("the matrix 1999", "chi")?;
            Ok(format!(
                "免 Key 老接口连接正常，返回 {} 条示例字幕。填上 OpenSubtitles API Key 可切新接口（数据更新、结果更全）。",
                found.len()
            ))
        }
    }

    export!(SubtitleMatch);
}
