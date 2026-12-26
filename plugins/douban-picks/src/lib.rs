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
            let cat = picks::category(&category_id).ok_or_else(|| fail("未知的豆瓣分类"))?;
            let settings: Value =
                serde_json::from_str(&host_config::get_config()).unwrap_or_default();
            let max_items = settings
                .get("max_items")
                .and_then(Value::as_u64)
                .unwrap_or(40)
                .clamp(1, 100) as usize;
            let start = match cursor {
                None => 0,
                Some(c) => c.parse::<usize>().map_err(|_| fail("无效的翻页参数"))?,
            };
            if start >= max_items {
                return Ok(BrowsePage {
                    items_json: "[]".into(),
                    next_cursor: None,
                });
            }
            let count = picks::PAGE_SIZE.min(max_items - start);
            let ts = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            // 豆瓣 Frodo 接口只认 App 的 User-Agent，普通 UA 会被 403/418。
            let res = host_http::send(&HttpRequest {
                method: "GET".into(),
                url: picks::request_url(cat, start, count, ts),
                headers: vec![("User-Agent".into(), picks::USER_AGENT.into())],
                body: None,
                timeout_ms: Some(10_000),
            })?;
            if res.status != 200 {
                return Err(fail("豆瓣暂未返回榜单"));
            }
            let mut items = picks::items(&res.body, count, cat.kind)
                .map_err(|_| fail("无法读取豆瓣榜单数据"))?;
            embed_posters(&mut items);
            let next_cursor = (items.len() == count && start + items.len() < max_items)
                .then(|| (start + items.len()).to_string());
            Ok(BrowsePage {
                items_json: serde_json::to_string(&items).map_err(|_| fail("无法展示豆瓣榜单"))?,
                next_cursor,
            })
        }
    }
    /// 豆瓣图防盗链、宿主加载 poster_url 带不了 App UA，所以插件自己
    /// 带 App UA 抓小图内嵌 data URI（宿主 0.7.15+ 放行小体积 data:image/*）。
    /// 每次调用预算 16 个 HTTP 请求，榜单已用 1 个，这里最多抓 PAGE_SIZE 张；
    /// 抓不到的保留原始豆瓣地址（img1 上的图浏览器可直连）。抓完删内部字段。
    fn embed_posters(items: &mut [Value]) {
        let mut attempts = 0usize;
        for item in items.iter_mut() {
            let src = item
                .as_object_mut()
                .and_then(|o| o.remove("_poster_src"))
                .and_then(|v| v.as_str().map(str::to_string));
            let Some(src) = src else { continue };
            if attempts >= picks::PAGE_SIZE {
                continue;
            }
            attempts += 1;
            let Ok(res) = host_http::send(&HttpRequest {
                method: "GET".into(),
                url: src,
                headers: vec![("User-Agent".into(), picks::USER_AGENT.into())],
                body: None,
                timeout_ms: Some(2_500),
            }) else {
                continue;
            };
            if res.status == 200
                && let Some(uri) = picks::data_uri(&res.body)
                && let Some(obj) = item.as_object_mut()
            {
                obj.insert("poster_url".into(), Value::String(uri));
            }
        }
    }

    export!(DoubanPicks);
}
