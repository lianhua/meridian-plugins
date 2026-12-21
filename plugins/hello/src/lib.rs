//! 示例插件：`task-ui-plugin`，读设置、带密钥请求、计数存 KV、定时运行。
//! 宿主调用全部放进 `#[cfg(target_arch = "wasm32")]` 的 `guest` 模块；
//! `settings` 是纯 Rust，`cargo test` 本机就能跑。

pub mod settings;

#[cfg(target_arch = "wasm32")]
mod guest {
    wit_bindgen::generate!({ world: "task-ui-plugin", path: "../../wit" });

    use exports::meridian::plugin::{task::Guest as Task, ui_actions::Guest as UiActions};
    use meridian::plugin::{
        host_config, host_http, host_kv, host_log, host_secrets,
        types::{HttpRequest, PluginError},
    };
    use serde_json::Value;

    use super::settings;

    struct Hello;

    fn err(code: &str, message: impl Into<String>) -> PluginError {
        PluginError {
            code: code.to_owned(),
            message: message.into(),
            retryable: false,
        }
    }

    fn config() -> Value {
        serde_json::from_str(&host_config::get_config()).unwrap_or_default()
    }

    /// 读一个密钥：取不到或为空都算未设置。
    fn secret(name: &str) -> Option<String> {
        host_secrets::get_secret(name)
            .ok()
            .flatten()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
    }

    /// 检测地址：带 `api_key` 时加 Authorization 头。
    fn ping() -> Result<String, PluginError> {
        let cfg = config();
        let url = settings::string(&cfg, "ping_url")
            .ok_or_else(|| err("NOT_CONFIGURED", "请先填写检测地址"))?;
        let mut headers = Vec::new();
        if let Some(key) = secret("api_key") {
            headers.push(("authorization".to_owned(), format!("Bearer {key}")));
        }
        let resp = host_http::send(&HttpRequest {
            method: "GET".to_owned(),
            url,
            headers,
            body: None,
            timeout_ms: Some(10_000),
        })?;
        Ok(format!("地址可访问，状态码 {}", resp.status))
    }

    /// 计数：KV 里存一个整数，+1 后写回，返回新值。
    fn count() -> Result<String, PluginError> {
        let mut n = host_kv::get("count")
            .ok()
            .flatten()
            .and_then(|b| String::from_utf8(b).ok())
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        n = n.wrapping_add(1);
        host_kv::set("count", n.to_string().as_bytes())?;
        Ok(format!("已计数 {n} 次"))
    }

    fn scheduled() -> Result<String, PluginError> {
        host_log::log(
            "info",
            &format!("定时任务触发：{}", settings::greeting(&config())),
        );
        if settings::boolean(&config(), "enabled_x", true) {
            ping()
        } else {
            Ok("开关已关闭，跳过".to_owned())
        }
    }

    impl UiActions for Hello {
        fn handle_action(action_id: String, _payload_json: String) -> Result<String, PluginError> {
            match action_id.as_str() {
                "hello" => Ok(settings::greeting(&config())),
                "ping" => ping(),
                "count" => count(),
                other => Err(err("UNKNOWN_ACTION", format!("不支持的操作：{other}"))),
            }
        }
    }

    impl Task for Hello {
        fn run_scheduled(_trigger_kind: String) -> Result<String, PluginError> {
            scheduled()
        }
    }

    export!(Hello);
}
