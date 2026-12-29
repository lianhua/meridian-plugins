#[cfg(any(test, target_arch = "wasm32"))]
mod page;

#[cfg(target_arch = "wasm32")]
mod guest {
    wit_bindgen::generate!({ world: "search-plugin", path: "../../wit" });

    use exports::meridian::plugin::{search::Guest as Search, ui_actions::Guest as Actions};
    use meridian::plugin::{
        host_http,
        types::{HttpRequest, PluginError, SearchCandidate, SearchQuery},
    };

    use super::page;

    struct SidHub;

    fn error(code: &str, message: &str) -> PluginError {
        PluginError {
            code: code.into(),
            message: message.into(),
            retryable: false,
        }
    }

    impl Search for SidHub {
        fn search_resources(query: SearchQuery) -> Result<Vec<SearchCandidate>, PluginError> {
            let Some(url) = page::search_url(&query.keyword) else {
                return Ok(Vec::new());
            };
            let response = host_http::send(&HttpRequest {
                method: "GET".into(),
                url,
                headers: vec![("accept".into(), "text/html".into())],
                body: None,
                timeout_ms: Some(8_000),
            })?;
            let items = page::response_candidates(response.status, &response.body)
                .map_err(|problem| error(problem.code(), problem.message()))?;
            Ok(items
                .into_iter()
                .map(|item| SearchCandidate {
                    candidate_id: item.id,
                    title: item.title,
                    size_bytes: None,
                    resolution: None,
                    source_tag: None,
                    subtitle_tag: None,
                    magnet_or_url: Some(item.link),
                    share_code: item.share_code,
                    extra_json: None,
                })
                .collect())
        }
    }

    impl Actions for SidHub {
        fn handle_action(action_id: String, _: String) -> Result<String, PluginError> {
            match action_id.as_str() {
                "about" => Ok("预览版：在「发现与订阅 → 选资源」搜索。仅支持公开搜索页直接提供的链接；若遇到站点验证，请通过浏览器选取资源，再用 Meridian 的现有入口导入。".into()),
                _ => Err(error("UNKNOWN_ACTION", "不支持的操作")),
            }
        }
    }

    export!(SidHub);
}
