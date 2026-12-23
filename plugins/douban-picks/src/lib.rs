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
    use std::time::{SystemTime, UNIX_EPOCH};

    struct DoubanPicks;

    fn fail(message: &str) -> PluginError {
        PluginError {
            code: "DOUBAN_UNAVAILABLE".into(),
            message: message.into(),
            retryable: false,
        }
    }

    impl Guest for DoubanPicks {
        fn list_categories() -> Result<String, PluginError> {
            let categories: Vec<Value> = CATEGORIES
                .iter()
                .map(|c| json!({"id": c.id, "name": c.name}))
                .collect();
            serde_json::to_string(&categories).map_err(|_| fail("无法读取豆瓣分类"))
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
            let cat = picks::category(&category_id).ok_or_else(|| fail("未知的豆瓣分类"))?;
            let settings: Value =
                serde_json::from_str(&host_config::get_config()).unwrap_or_default();
            let limit = settings
                .get("max_items")
                .and_then(Value::as_u64)
                .unwrap_or(40)
                .clamp(1, 100) as usize;
            let ts = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            // 豆瓣 Frodo 接口只认 App 的 User-Agent，普通 UA 会被 403/418。
            let res = host_http::send(&HttpRequest {
                method: "GET".into(),
                url: picks::request_url(cat, limit, ts),
                headers: vec![("User-Agent".into(), picks::USER_AGENT.into())],
                body: None,
                timeout_ms: Some(10_000),
            })?;
            if res.status != 200 {
                return Err(fail("豆瓣暂未返回榜单"));
            }
            let items = picks::items(&res.body, limit, cat.kind)
                .map_err(|_| fail("无法读取豆瓣榜单数据"))?;
            Ok(BrowsePage {
                items_json: serde_json::to_string(&items).map_err(|_| fail("无法展示豆瓣榜单"))?,
                next_cursor: None,
            })
        }
    }
    export!(DoubanPicks);
}
