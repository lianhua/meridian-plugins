#[cfg(any(test, target_arch = "wasm32"))]
mod api;
#[cfg(any(test, target_arch = "wasm32"))]
mod episodes;

#[cfg(target_arch = "wasm32")]
mod guest {
    wit_bindgen::generate!({ world: "search-task-plugin", path: "../../wit" });

    use std::time::{SystemTime, UNIX_EPOCH};

    use exports::meridian::plugin::{
        search::Guest as Search, task::Guest as Task, ui_actions::Guest as Actions,
    };
    use meridian::plugin::{
        host_config, host_http, host_kv, host_secrets,
        types::{HttpRequest, MediaKind, PluginError, SearchCandidate, SearchQuery},
    };
    use serde_json::{Value, json};

    use super::api::{self, ApiError};

    struct Juying;

    fn fail(err: ApiError) -> PluginError {
        PluginError {
            code: err.code,
            message: err.message,
            retryable: err.retryable,
        }
    }

    fn no_key() -> PluginError {
        fail(ApiError::new(
            "MISSING_API_KEY",
            "请先在插件设置里填写聚影个人 API Key",
            false,
        ))
    }

    fn config() -> Value {
        serde_json::from_str(&host_config::get_config()).unwrap_or_default()
    }

    fn key() -> Result<String, PluginError> {
        host_secrets::get_secret("api_key")?
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .ok_or_else(no_key)
    }

    fn send(method: &str, path: &str, body: Option<Value>) -> Result<Value, PluginError> {
        let base = api::base(config().get("route").and_then(Value::as_str));
        let mut headers = vec![
            ("x-api-key".to_owned(), key()?),
            ("accept".to_owned(), "application/json".to_owned()),
        ];
        if body.is_some() {
            headers.push(("content-type".to_owned(), "application/json".to_owned()));
        }
        let response = host_http::send(&HttpRequest {
            method: method.to_owned(),
            url: format!("{base}{path}"),
            headers,
            body: body.map(|b| b.to_string().into_bytes()),
            timeout_ms: Some(10_000),
        })?;
        let retry_after = response
            .headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("retry-after"))
            .and_then(|(_, v)| v.trim().parse::<u32>().ok());
        let text = String::from_utf8_lossy(&response.body);
        if !(200..300).contains(&response.status) {
            return Err(fail(api::response_error(
                response.status,
                &text,
                retry_after,
            )));
        }
        serde_json::from_str(&text).map_err(|_| fail(ApiError::bad_response()))
    }

    fn now() -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0))
    }

    fn cached_resources(id: u64) -> Result<Vec<api::Resource>, PluginError> {
        let cache_key = format!("res:{id}");
        if let Ok(Some(bytes)) = host_kv::get(&cache_key)
            && let Ok(text) = std::str::from_utf8(&bytes)
            && let Ok(entry) = serde_json::from_str::<api::CacheEntry>(text)
            && now().saturating_sub(entry.at) < api::CACHE_TTL_SECS
        {
            return Ok(api::parse_resources(&entry.data));
        }
        let data = send("GET", &api::resource_path(id), None)?;
        if let Ok(bytes) = serde_json::to_vec(&api::CacheEntry {
            at: now(),
            data: data.clone(),
        }) {
            let _ = host_kv::set(&cache_key, &bytes);
        }
        Ok(api::parse_resources(&data))
    }

    fn search(query: &SearchQuery) -> Result<Vec<SearchCandidate>, PluginError> {
        let keyword = query.keyword.trim();
        if keyword.is_empty() {
            return Ok(Vec::new());
        }
        let kind = match query.kind {
            Some(MediaKind::Movie) => Some("movie"),
            Some(MediaKind::Tv) => Some("tv"),
            Some(MediaKind::Anime) => Some("anime"),
            _ => None,
        };
        let data = send("GET", &api::search_path(keyword, kind), None)?;
        let mut out = Vec::new();
        for movie in api::parse_movies(&data).into_iter().take(api::MAX_MOVIES) {
            let mut resources = cached_resources(movie.id)?;
            if query.season.is_some() || query.episode.is_some() {
                resources.retain(|r| {
                    !matches!(
                        r.episodes.covers(query.season, query.episode),
                        Some(false)
                    )
                });
            }
            resources.sort_by_key(|r| {
                std::cmp::Reverse(api::resource_score(r, query.season, query.episode))
            });
            for (index, resource) in resources.into_iter().enumerate() {
                if let Some(item) = api::candidate(&movie, &resource, index) {
                    out.push(SearchCandidate {
                        candidate_id: item.id,
                        title: item.title,
                        size_bytes: item.size_bytes,
                        resolution: item.resolution,
                        source_tag: item.source_tag,
                        subtitle_tag: item.subtitle_tag,
                        magnet_or_url: Some(item.link),
                        share_code: item.share_code,
                        extra_json: item.extra_json,
                    });
                }
                if out.len() == api::MAX_CANDIDATES {
                    return Ok(out);
                }
            }
        }
        Ok(out)
    }

    fn checkin() -> Result<Value, PluginError> {
        send("POST", "/api/key/v1/checkin/do/", Some(json!({})))
    }

    fn stats() -> Result<Value, PluginError> {
        send("GET", "/api/key/v1/checkin/stats/", None)
    }

    impl Search for Juying {
        fn search_resources(query: SearchQuery) -> Result<Vec<SearchCandidate>, PluginError> {
            search(&query)
        }
    }

    impl Task for Juying {
        fn run_scheduled(_trigger_kind: String) -> Result<String, PluginError> {
            let summary = api::checkin_summary(&checkin()?);
            Ok(json!({ "summary": summary }).to_string())
        }
    }

    impl Actions for Juying {
        fn handle_action(action_id: String, _payload_json: String) -> Result<String, PluginError> {
            match action_id.as_str() {
                "test" => {
                    send("GET", "/api/read/v1/", None)?;
                    Ok("连接正常：聚影个人 API Key 已就绪".to_owned())
                }
                "checkin" => Ok(api::checkin_summary(&checkin()?)),
                "stats" => Ok(api::checkin_summary(&stats()?)),
                "points" => {
                    let base = api::base(config().get("route").and_then(Value::as_str));
                    let data = stats().unwrap_or(Value::Null);
                    Ok(api::points_view(&data, &format!("{base}/")).to_string())
                }
                other => Err(fail(ApiError::new(
                    "UNKNOWN_ACTION",
                    &format!("不支持的操作：{other}"),
                    false,
                ))),
            }
        }
    }

    export!(Juying);
}
