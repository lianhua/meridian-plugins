#[cfg(any(test, target_arch = "wasm32"))]
mod parser;

#[cfg(target_arch = "wasm32")]
mod guest {
    wit_bindgen::generate!({ world: "search-plugin", path: "../../wit" });

    use super::parser;
    use exports::meridian::plugin::{search::Guest as Search, ui_actions::Guest as Actions};
    use meridian::plugin::{
        host_http,
        types::{HttpRequest, PluginError, SearchCandidate, SearchQuery},
    };

    struct Dygang;

    fn fail(code: &str, message: &str) -> PluginError {
        PluginError {
            code: code.into(),
            message: message.into(),
            retryable: false,
        }
    }

    fn fetch(
        method: &str,
        url: &str,
        body: Option<Vec<u8>>,
    ) -> Result<(u16, Vec<(String, String)>, Vec<u8>), PluginError> {
        let mut headers = vec![("accept".into(), "text/html".into())];
        if body.is_some() {
            headers.push((
                "content-type".into(),
                "application/x-www-form-urlencoded".into(),
            ));
        }
        let response = host_http::send(&HttpRequest {
            method: method.into(),
            url: url.into(),
            headers,
            body,
            timeout_ms: Some(15_000),
        })?;
        Ok((response.status, response.headers, response.body))
    }

    fn search(q: &SearchQuery) -> Result<Vec<SearchCandidate>, PluginError> {
        let keyword = q.keyword.trim();
        if keyword.is_empty() {
            return Ok(Vec::new());
        }
        let form = parser::search_form(keyword);
        let (status, headers, body) = fetch(
            "POST",
            "https://www.dygangs.me/e/search/index.php",
            Some(form.into_bytes()),
        )?;
        let location = headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("location"))
            .map(|(_, v)| v.clone());
        let search_html = if matches!(status, 301 | 302 | 303 | 307 | 308) {
            let path =
                location.ok_or_else(|| fail("SITE_UNAVAILABLE", "电影港搜索没有返回跳转地址"))?;
            let url = url::Url::parse("https://www.dygangs.me/e/search/index.php")
                .and_then(|u| u.join(&path))
                .map_err(|_| fail("SITE_UNAVAILABLE", "电影港搜索跳转地址无效"))?;
            let (s, _, b) = fetch("GET", url.as_str(), None)?;
            if s != 200 {
                return Err(fail("SITE_UNAVAILABLE", &format!("电影港搜索返回 {s}")));
            }
            b
        } else if status == 200 {
            body
        } else {
            return Err(fail(
                "SITE_UNAVAILABLE",
                &format!("电影港搜索返回 {status}"),
            ));
        };
        let links = parser::detail_links(&search_html);
        let mut out = Vec::new();
        for link in links.into_iter().take(12) {
            let (s, _, b) = fetch("GET", &link)
                .map_err(|_| fail("SITE_UNAVAILABLE", "电影港详情页请求失败"))?;
            if s != 200 {
                continue;
            }
            if let Some(item) = parser::detail(&b, &link) {
                for (index, magnet) in item.magnets.iter().enumerate() {
                    out.push(SearchCandidate {
                        candidate_id: format!("{}:{index}", item.id),
                        title: item.title.clone(),
                        size_bytes: None,
                        resolution: item.resolution.clone(),
                        source_tag: Some("电影港".into()),
                        subtitle_tag: item.subtitle.clone(),
                        magnet_or_url: Some(magnet.clone()),
                        share_code: None,
                        extra_json: Some(
                            serde_json::json!({
                                "published": item.date,
                                "episode_label": item.episode
                            })
                            .to_string(),
                        ),
                    });
                }
            }
        }
        Ok(out)
    }

    impl Search for Dygang {
        fn search_resources(q: SearchQuery) -> Result<Vec<SearchCandidate>, PluginError> {
            search(&q)
        }
    }
    impl Actions for Dygang {
        fn handle_action(id: String, _: String) -> Result<String, PluginError> {
            match id.as_str() {
                "about" => Ok("输入片名后，插件读取电影港公开搜索页和详情页中的磁力链接；分辨率、季集和日期会显示在标题前。".into()),
                _ => Err(fail("UNKNOWN_ACTION", "不支持的操作")),
            }
        }
    }
    export!(Dygang);
}
