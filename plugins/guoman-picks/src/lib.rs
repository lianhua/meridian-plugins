#[cfg(any(test, target_arch = "wasm32"))]
mod picks;

#[cfg(target_arch = "wasm32")]
mod guest {
    wit_bindgen::generate!({ world: "browse-plugin", path: "../../wit" });

    use super::picks::{self, CATEGORIES};
    use exports::meridian::plugin::browse::Guest;
    use meridian::plugin::{
        host_config, host_http,
        types::{BrowsePage, HttpRequest, PluginError},
    };
    use serde_json::{Value, json};

    struct GuomanPicks;

    fn fail(message: &str) -> PluginError {
        PluginError {
            code: "GUOMAN_UNAVAILABLE".into(),
            message: message.into(),
            retryable: false,
        }
    }

    impl Guest for GuomanPicks {
        fn list_categories() -> Result<String, PluginError> {
            let categories: Vec<Value> = CATEGORIES
                .iter()
                .map(|c| json!({"id": c.id, "name": c.name}))
                .collect();
            serde_json::to_string(&categories).map_err(|_| fail("无法读取国漫分类"))
        }

        fn fetch_category(
            category_id: String,
            cursor: Option<String>,
        ) -> Result<BrowsePage, PluginError> {
            if cursor.is_some() {
                return Ok(BrowsePage {
                    items_json: "[]".into(),
                    next_cursor: None,
                });
            }
            let cat = picks::category(&category_id).ok_or_else(|| fail("未知的国漫分类"))?;
            let settings: Value =
                serde_json::from_str(&host_config::get_config()).unwrap_or_default();
            let limit = settings
                .get("max_items")
                .and_then(Value::as_u64)
                .unwrap_or(40)
                .clamp(1, 100) as usize;
            let min_votes = settings
                .get("min_votes")
                .and_then(Value::as_u64)
                .unwrap_or(200);
            let res = host_http::send(&HttpRequest {
                method: "POST".into(),
                url: "https://api.bgm.tv/v0/search/subjects?limit=50".into(),
                headers: vec![
                    (
                        "User-Agent".into(),
                        "lianhua/meridian-plugins (https://github.com/lianhua/meridian-plugins)"
                            .into(),
                    ),
                    ("Content-Type".into(), "application/json".into()),
                ],
                body: Some(picks::search_body(cat).into_bytes()),
                timeout_ms: Some(10_000),
            })?;
            if res.status != 200 {
                return Err(fail("Bangumi 暂未返回国漫榜单"));
            }
            let items = picks::items(&res.body, min_votes, limit)
                .map_err(|_| fail("无法读取 Bangumi 国漫数据"))?;
            Ok(BrowsePage {
                items_json: serde_json::to_string(&items).map_err(|_| fail("无法展示国漫榜单"))?,
                next_cursor: None,
            })
        }
    }
    export!(GuomanPicks);
}
