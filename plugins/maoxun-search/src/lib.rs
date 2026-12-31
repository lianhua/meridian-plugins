#[cfg(any(test, target_arch = "wasm32"))]
mod api;

#[cfg(target_arch = "wasm32")]
mod guest {
    wit_bindgen::generate!({ world: "search-plugin", path: "../../wit" });

    use exports::meridian::plugin::{search::Guest as Search, ui_actions::Guest as Actions};
    use meridian::plugin::{
        host_config, host_http, host_kv, host_secrets,
        types::{HttpRequest, MediaKind, PluginError, SearchCandidate, SearchQuery},
    };
    use serde_json::Value;

    use super::api::{self, ApiError};

    struct Maoxun;

    fn fail(err: ApiError) -> PluginError {
        PluginError {
            code: err.code,
            message: err.message,
            retryable: err.retryable,
        }
    }

    fn config() -> Value {
        serde_json::from_str(&host_config::get_config()).unwrap_or_default()
    }

    fn flag(key: &str) -> bool {
        config().get(key).and_then(Value::as_bool).unwrap_or(false)
    }

    fn not_configured() -> PluginError {
        fail(ApiError::new(
            "NOT_CONFIGURED",
            "请先在插件设置里填写猫寻影视用户名和密码",
            false,
        ))
    }

    fn username() -> Result<String, PluginError> {
        config()
            .get("username")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .ok_or_else(not_configured)
    }

    fn password() -> Result<String, PluginError> {
        host_secrets::get_secret("password")?
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .ok_or_else(not_configured)
    }

    type Response = (u16, Vec<(String, String)>, Vec<u8>);

    fn send(
        method: &str,
        path: &str,
        body: Option<Vec<u8>>,
        headers: Vec<(String, String)>,
    ) -> Result<Response, PluginError> {
        let response = host_http::send(&HttpRequest {
            method: method.into(),
            url: format!("{}{}", api::BASE, path),
            headers,
            body,
            timeout_ms: Some(15_000),
        })?;
        Ok((response.status, response.headers, response.body))
    }

    fn sid_from(headers: &[(String, String)]) -> Option<String> {
        headers
            .iter()
            .filter(|(k, _)| k.eq_ignore_ascii_case("set-cookie"))
            .find_map(|(_, v)| api::cookie_value(v, "express.sid"))
    }

    /// 用设置里的账号密码登录，并把新会话写入实例 KV。
    fn login() -> Result<String, PluginError> {
        let username = username()?;
        let password = password()?;
        let (status, headers, body) = send(
            "GET",
            "/login",
            None,
            vec![("accept".into(), "text/html".into())],
        )?;
        if status != 200 {
            return Err(fail(api::http_error(status, "猫寻影视登录页")));
        }
        let html = String::from_utf8_lossy(&body);
        let csrf = api::extract_csrf(&html).ok_or_else(|| {
            fail(ApiError::new(
                "LOGIN_FAILED",
                "猫寻影视登录页里没有找到 CSRF 令牌",
                false,
            ))
        })?;
        let sid = sid_from(&headers).unwrap_or_default();
        let mut post_headers = vec![
            ("accept".into(), "application/json".into()),
            (
                "content-type".into(),
                "application/x-www-form-urlencoded".into(),
            ),
            ("x-csrf-token".into(), csrf.clone()),
            ("origin".into(), api::BASE.into()),
            ("referer".into(), format!("{}/login", api::BASE)),
        ];
        if !sid.is_empty() {
            post_headers.push(("cookie".into(), format!("express.sid={sid}")));
        }
        let (status, headers, body) = send(
            "POST",
            "/login",
            Some(api::login_form(&username, &password, &csrf).into_bytes()),
            post_headers,
        )?;
        if status == 401 || status == 403 {
            return Err(fail(ApiError::new(
                "AUTH_FAILED",
                "猫寻影视账号或密码不正确，请在插件设置里检查",
                false,
            )));
        }
        if !api::is_login_success(status, &String::from_utf8_lossy(&body)) {
            return Err(fail(ApiError::new(
                "LOGIN_FAILED",
                &format!("猫寻影视登录失败（{status}）"),
                status >= 500,
            )));
        }
        let new_sid = sid_from(&headers).ok_or_else(|| {
            fail(ApiError::new(
                "LOGIN_FAILED",
                "猫寻影视登录后没有返回会话",
                false,
            ))
        })?;
        host_kv::set("session", new_sid.as_bytes())?;
        Ok(new_sid)
    }

    fn session() -> Result<String, PluginError> {
        if let Ok(Some(bytes)) = host_kv::get("session")
            && let Ok(text) = String::from_utf8(bytes)
            && !text.trim().is_empty()
        {
            return Ok(text.trim().to_owned());
        }
        login()
    }

    /// 带会话 GET；会话过期（401）时自动重新登录一次。
    fn get_authorised(path: &str) -> Result<String, PluginError> {
        let mut sid = session()?;
        for attempt in 0..2 {
            let (status, _, body) = send(
                "GET",
                path,
                None,
                vec![
                    ("accept".into(), "application/json".into()),
                    ("cookie".into(), format!("express.sid={sid}")),
                ],
            )?;
            let text = String::from_utf8_lossy(&body).into_owned();
            if api::is_not_authorised(status, &text) {
                if attempt == 0 {
                    sid = login()?;
                    continue;
                }
                return Err(fail(ApiError::new(
                    "AUTH_FAILED",
                    "猫寻影视登录状态失效，请检查账号密码",
                    false,
                )));
            }
            if status != 200 {
                return Err(fail(api::http_error(status, "猫寻影视资源接口")));
            }
            return Ok(text);
        }
        Err(fail(ApiError::new(
            "AUTH_FAILED",
            "猫寻影视登录状态失效，请检查账号密码",
            false,
        )))
    }

    fn search(q: &SearchQuery) -> Result<Vec<SearchCandidate>, PluginError> {
        let keyword = q.keyword.trim();
        if keyword.is_empty() {
            return Ok(Vec::new());
        }
        let (status, _, body) = send(
            "GET",
            &api::search_path(keyword, api::SEARCH_LIMIT),
            None,
            vec![("accept".into(), "application/json".into())],
        )?;
        if status != 200 {
            return Err(fail(api::http_error(status, "猫寻影视搜索")));
        }
        let items = api::parse_media_search(&String::from_utf8_lossy(&body)).map_err(fail)?;
        let kind = q.kind.map(|k| match k {
            MediaKind::Movie => "movie",
            MediaKind::Tv => "tv",
            MediaKind::Anime => "anime",
        });
        let picked = api::rank_media(items, keyword, kind);
        let refresh = flag("refresh");
        let include_all = flag("all_providers");
        let mut out = Vec::new();
        let mut first = true;
        for media in picked.into_iter().take(api::MAX_MEDIA) {
            if out.len() >= api::MAX_CANDIDATES {
                break;
            }
            let Some(media_id) = api::safe_media_id(&media.id) else {
                continue;
            };
            let text = match get_authorised(&api::resources_path(&media_id, refresh)) {
                Ok(text) => text,
                Err(err) if first => return Err(err),
                Err(_) => continue,
            };
            first = false;
            let Ok(body) = api::parse_resources(&text) else {
                continue;
            };
            if body.configured == Some(false) {
                return Err(fail(ApiError::new(
                    "SITE_UNAVAILABLE",
                    "猫寻影视尚未配置资源聚合服务",
                    false,
                )));
            }
            let Some(results) = body.results else {
                continue;
            };
            for candidate in api::candidates(&media, &results, include_all) {
                if out.len() >= api::MAX_CANDIDATES {
                    break;
                }
                out.push(SearchCandidate {
                    candidate_id: candidate.id,
                    title: candidate.title,
                    size_bytes: candidate.size_bytes,
                    resolution: candidate.resolution,
                    source_tag: candidate.source_tag,
                    subtitle_tag: candidate.subtitle_tag,
                    magnet_or_url: Some(candidate.link),
                    share_code: candidate.share_code,
                    extra_json: Some(candidate.extra_json),
                });
            }
        }
        Ok(out)
    }

    impl Search for Maoxun {
        fn search_resources(q: SearchQuery) -> Result<Vec<SearchCandidate>, PluginError> {
            search(&q)
        }
    }

    impl Actions for Maoxun {
        fn handle_action(action_id: String, payload_json: String) -> Result<String, PluginError> {
            match action_id.as_str() {
                "test" => {
                    let user = username()?;
                    let _ = password()?;
                    login()?;
                    Ok(format!("登录成功：猫寻影视账号 {user} 的会话已保存"))
                }
                "resolve" => {
                    let payload: Value = serde_json::from_str(&payload_json).unwrap_or_default();
                    let url = payload
                        .get("url")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .unwrap_or("");
                    if url.starts_with("magnet:?")
                        || url.starts_with("https://")
                        || url.starts_with("http://")
                    {
                        Ok(url.to_owned())
                    } else {
                        Err(fail(ApiError::new(
                            "NOT_FOUND",
                            "这个资源没有可用的链接",
                            false,
                        )))
                    }
                }
                "about" => Ok("在「发现与订阅 → 选资源」搜索片名，插件会用设置里的猫寻影视账号登录，读取该片在猫寻聚合到的 115 分享、磁力与其他网盘资源。默认只显示 Meridian 可直接取用的 115 与磁力；其他网盘可在设置里打开，仅作参考，无法直接下载。".into()),
                _ => Err(fail(ApiError::new("UNKNOWN_ACTION", "不支持的操作", false))),
            }
        }
    }

    export!(Maoxun);
}
