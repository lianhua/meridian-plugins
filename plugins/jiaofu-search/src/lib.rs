#[cfg(any(test, target_arch = "wasm32"))]
mod api;

#[cfg(target_arch = "wasm32")]
mod guest {
    wit_bindgen::generate!({ world: "search-plugin", path: "../../wit" });

    use exports::meridian::plugin::{search::Guest as Search, ui_actions::Guest as Actions};
    use meridian::plugin::{
        host_http, host_kv, host_secrets,
        types::{HttpRequest, MediaKind, PluginError, SearchCandidate, SearchQuery},
    };
    use serde_json::Value;

    use super::api::{self, SiteResource};

    struct Jiaofu;

    fn fail(code: &str, message: &str, retryable: bool) -> PluginError {
        PluginError {
            code: code.into(),
            message: message.into(),
            retryable,
        }
    }

    fn not_configured() -> PluginError {
        fail(
            "NOT_CONFIGURED",
            "请先在插件设置里粘贴教父登录后的 app_auth Cookie",
            false,
        )
    }

    /// `app_auth` 存在凭据保险箱，由用户在浏览器登录后复制提供。
    fn app_auth() -> Result<String, PluginError> {
        host_secrets::get_secret("app_auth")?
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .ok_or_else(not_configured)
    }

    /// `browser_verified` 是插件自己算 PoW 换来的，存实例 KV。
    fn verified_cookie() -> Option<String> {
        host_kv::get("browser_verified")
            .ok()
            .flatten()
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
    }

    fn store_verified(value: &str) {
        let _ = host_kv::set("browser_verified", value.as_bytes());
    }

    type HttpResponse = (u16, Vec<(String, String)>, Vec<u8>);

    fn raw_send(url: &str, body: Option<Vec<u8>>) -> Result<HttpResponse, PluginError> {
        let mut headers = vec![("accept".into(), "*/*".into())];
        if body.is_some() {
            headers.push((
                "content-type".into(),
                "application/x-www-form-urlencoded".into(),
            ));
        }
        let mut cookies = format!("app_auth={}", app_auth()?);
        if let Some(verified) = verified_cookie() {
            cookies.push_str(&format!("; browser_verified={verified}"));
        }
        headers.push(("cookie".into(), cookies));
        headers.push(("referer".into(), format!("{}/", api::BASE)));
        let response = host_http::send(&HttpRequest {
            method: if body.is_some() { "POST" } else { "GET" }.into(),
            url: url.into(),
            headers,
            body,
            timeout_ms: Some(20_000),
        })?;
        Ok((response.status, response.headers, response.body))
    }

    /// 求解一次 PoW 并把新 cookie 存 KV。
    fn solve_pow() -> Result<(), PluginError> {
        // 1. 访问首页确认是挑战页，取可能内嵌的挑战 ID。
        let (status, _, body) = raw_send(&format!("{}/", api::BASE), None)?;
        if status != 200 {
            return Err(fail(
                "SITE_UNAVAILABLE",
                &format!("教父站点返回 {status}"),
                status >= 500,
            ));
        }
        let html = String::from_utf8_lossy(&body).into_owned();
        if !api::is_challenge(&html) {
            // 已经放行（browser_verified 还有效），无需再验证。
            return Ok(());
        }
        let challenge_id = api::extract_challenge_id(&html);
        let _ = challenge_id; // 实测无 ID 也能走通，保留解析以备站点改动。
        // 2. 取挑战参数 {N, x, t, challenge_id}。
        let (status, _, body) = raw_send(&format!("{}/res/pow", api::BASE), None)?;
        if status != 200 {
            return Err(fail(
                "SITE_UNAVAILABLE",
                &format!("教父 PoW 挑战接口返回 {status}"),
                status >= 500,
            ));
        }
        let challenge: Value = serde_json::from_slice(&body)
            .map_err(|_| fail("SITE_UNAVAILABLE", "教父 PoW 挑战参数无效", false))?;
        let n = challenge
            .get("N")
            .and_then(Value::as_str)
            .ok_or_else(|| fail("SITE_UNAVAILABLE", "教父 PoW 挑战缺少 N", false))?;
        let x = challenge
            .get("x")
            .and_then(Value::as_str)
            .ok_or_else(|| fail("SITE_UNAVAILABLE", "教父 PoW 挑战缺少 x", false))?;
        let t = challenge
            .get("t")
            .and_then(Value::as_u64)
            .ok_or_else(|| fail("SITE_UNAVAILABLE", "教父 PoW 挑战缺少 t", false))?;
        let cid = challenge
            .get("challenge_id")
            .and_then(Value::as_str)
            .unwrap_or_default();
        // 3. 本地求解（约 1~2 秒）。
        let y = api::solve_pow(n, x, t)
            .ok_or_else(|| fail("SITE_UNAVAILABLE", "教父 PoW 求解失败", false))?;
        // 4. 提交求解结果。
        let mut form = format!("y={y}");
        if !cid.is_empty() {
            form.push_str(&format!("&id={}", percent_encode(cid)));
        }
        let (status, headers, body) =
            raw_send(&format!("{}/res/pow", api::BASE), Some(form.into_bytes()))?;
        if status != 200 {
            return Err(fail(
                "SITE_UNAVAILABLE",
                &format!("教父 PoW 提交返回 {status}"),
                status >= 500,
            ));
        }
        let ok = serde_json::from_slice::<Value>(&body)
            .ok()
            .and_then(|v| v.get("success").and_then(Value::as_bool))
            .unwrap_or(false);
        if !ok {
            return Err(fail("SITE_UNAVAILABLE", "教父 PoW 验证未通过", false));
        }
        let verified = api::browser_verified_from(&headers)
            .ok_or_else(|| fail("SITE_UNAVAILABLE", "教父 PoW 通过但没有下发 Cookie", false))?;
        store_verified(&verified);
        Ok(())
    }

    fn percent_encode(text: &str) -> String {
        percent_encoding::utf8_percent_encode(text, percent_encoding::NON_ALPHANUMERIC).to_string()
    }

    /// 带登录态请求；遇 PoW 挑战页自动求解重试一次。
    fn get_json(path_with_query: &str) -> Result<(String, String), PluginError> {
        let url = format!("{}{}", api::BASE, path_with_query);
        for attempt in 0..2 {
            let (status, _, body) = raw_send(&url, None)?;
            let text = String::from_utf8_lossy(&body).into_owned();
            if status == 200 && api::is_challenge(&text) {
                if attempt == 0 {
                    solve_pow()?;
                    continue;
                }
                return Err(fail("SITE_UNAVAILABLE", "教父 PoW 验证反复未通过", false));
            }
            if status == 200 && api::is_not_logged_in(&text) {
                return Err(fail(
                    "AUTH_FAILED",
                    "教父 app_auth Cookie 已失效，请在浏览器重新登录后更新插件设置",
                    false,
                ));
            }
            if status != 200 {
                return Err(fail(
                    "SITE_UNAVAILABLE",
                    &format!("教父接口返回 {status}"),
                    status >= 500,
                ));
            }
            // JSON 接口可能回 HTML 挑战页，已在上面拦掉；这里再兜底一次。
            if !text.trim_start().starts_with('{') {
                if attempt == 0 {
                    solve_pow()?;
                    continue;
                }
                return Err(fail("SITE_UNAVAILABLE", "教父接口响应异常", false));
            }
            return Ok((text, url));
        }
        Err(fail("SITE_UNAVAILABLE", "教父接口请求失败", false))
    }

    fn kind_label(kind: Option<MediaKind>) -> Option<&'static str> {
        kind.map(|k| match k {
            MediaKind::Movie => "movie",
            MediaKind::Tv => "tv",
            MediaKind::Anime => "anime",
        })
    }

    fn resource_candidate(
        media: &api::SiteMedia,
        resource: &SiteResource,
        index: usize,
    ) -> SearchCandidate {
        let mut extra = serde_json::json!({
            "info_hash": resource.hash,
            "media_id": media.id,
            "site": "教父",
        });
        if let Some(label) = &resource.quality_label {
            extra["quality_label"] = Value::String(label.clone());
        }
        if let Some(id) = &resource.resource_id {
            extra["resource_id"] = Value::String(id.clone());
        }
        let mut title = resource.title.clone();
        if title.is_empty() {
            title = format!("{} ({})", media.title, media.year.unwrap_or(0));
        }
        let subtitle = resource
            .quality_label
            .as_deref()
            .and_then(api::subtitle_from_quality);
        SearchCandidate {
            candidate_id: format!(
                "{}:{}",
                media.id,
                resource
                    .resource_id
                    .clone()
                    .unwrap_or_else(|| format!("m{index}"))
            ),
            magnet_or_url: Some(api::magnet_url(&resource.hash, &title)),
            title,
            size_bytes: resource.size_bytes,
            resolution: resource.resolution.clone(),
            source_tag: Some("教父".into()),
            subtitle_tag: subtitle,
            share_code: None,
            extra_json: Some(extra.to_string()),
        }
    }

    fn search(q: &SearchQuery) -> Result<Vec<SearchCandidate>, PluginError> {
        let keyword = q.keyword.trim();
        if keyword.is_empty() {
            return Ok(Vec::new());
        }
        app_auth()?; // 未配置时尽早给出清晰错误。
        let path = format!("/res/search?q={}", percent_encode(keyword));
        let (body, _) = get_json(&path)?;
        let media = api::parse_search(&body)
            .map_err(|e| fail("PARSE_ERROR", &format!("教父搜索结果解析失败：{e}"), false))?;
        let ranked = api::rank_media(media, keyword, kind_label(q.kind));
        let mut out = Vec::new();
        let mut first_media = true;
        for item in ranked.into_iter().take(api::MAX_MEDIA) {
            if out.len() >= api::MAX_CANDIDATES {
                break;
            }
            let path = format!("/res/downurl/{}/{}?tab=bt", item.dir, item.id);
            let (text, _) = match get_json(&path) {
                Ok(ok) => ok,
                Err(err) if first_media => return Err(err),
                Err(_) => continue,
            };
            first_media = false;
            let resources = match api::parse_downurl(&text) {
                Ok(list) => list,
                Err(_) => continue,
            };
            for (index, resource) in resources
                .into_iter()
                .take(api::MAX_MAGNETS_PER_MEDIA)
                .enumerate()
            {
                if out.len() >= api::MAX_CANDIDATES {
                    break;
                }
                out.push(resource_candidate(&item, &resource, index));
            }
        }
        Ok(out)
    }

    impl Search for Jiaofu {
        fn search_resources(q: SearchQuery) -> Result<Vec<SearchCandidate>, PluginError> {
            search(&q)
        }
    }

    impl Actions for Jiaofu {
        fn handle_action(action_id: String, payload_json: String) -> Result<String, PluginError> {
            match action_id.as_str() {
                "test" => {
                    let _ = app_auth()?;
                    let (body, _) = get_json("/res/search?q=test")?;
                    let count = api::parse_search(&body).map(|m| m.len()).unwrap_or(0);
                    Ok(format!(
                        "教父登录有效，测试搜索返回 {count} 个结果；PoW 验证已自动完成"
                    ))
                }
                "resolve" => {
                    let payload: Value = serde_json::from_str(&payload_json).unwrap_or_default();
                    let url = payload
                        .get("url")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .unwrap_or("");
                    if url.starts_with("magnet:?") {
                        Ok(url.to_owned())
                    } else {
                        Err(fail("NOT_FOUND", "这个资源没有可用的链接", false))
                    }
                }
                "about" => Ok("在「发现与订阅 → 选资源」搜索片名，插件会自动完成教父站点的 PoW 浏览器验证并读取磁力资源。登录用你在浏览器登录后复制的 app_auth Cookie（插件设置里粘贴），Cookie 失效时重新登录一次并更新即可；插件不会用密码自动登录，避免触发站点的登录风控。".into()),
                _ => Err(fail("UNKNOWN_ACTION", "不支持的操作", false)),
            }
        }
    }

    export!(Jiaofu);
}
