//! 纯逻辑：只处理 JSON，不碰宿主。本地 `cargo test` 可直接测。

use serde_json::Value;

/// 配置里取字符串：去空白，空字符串算未设置。
pub fn string(cfg: &Value, key: &str) -> Option<String> {
    cfg.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// 配置里取布尔：缺失或不是布尔时用默认值。
pub fn boolean(cfg: &Value, key: &str, default: bool) -> bool {
    cfg.get(key).and_then(Value::as_bool).unwrap_or(default)
}

/// 配置里取整数：缺失或不是数字时用默认值。
pub fn number(cfg: &Value, key: &str, default: i64) -> i64 {
    cfg.get(key)
        .and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)))
        .unwrap_or(default)
}

/// 拼问候语：无自定义时用默认文案；`limit` 只取 0..=100 的范围。
pub fn greeting(cfg: &Value) -> String {
    let text = string(cfg, "greeting").unwrap_or_else(|| "你好，Meridian".to_owned());
    let limit = number(cfg, "limit", 10).clamp(0, 100);
    format!("{text}（limit={limit}）")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn string_trims_and_rejects_empty() {
        let cfg = json!({ "greeting": "  你好  ", "ping_url": "   " });
        assert_eq!(string(&cfg, "greeting"), Some("你好".to_owned()));
        assert_eq!(string(&cfg, "ping_url"), None);
        assert_eq!(string(&cfg, "missing"), None);
    }

    #[test]
    fn defaults_when_missing() {
        let cfg = json!({});
        assert_eq!(boolean(&cfg, "enabled_x", true), true);
        assert_eq!(number(&cfg, "limit", 10), 10);
    }

    #[test]
    fn greeting_uses_default_and_clamps_limit() {
        assert_eq!(greeting(&json!({})), "你好，Meridian（limit=10）");
        assert_eq!(
            greeting(&json!({ "greeting": "Hi", "limit": 999 })),
            "Hi（limit=100）"
        );
    }
}
