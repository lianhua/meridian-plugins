//! Meridian notification channel for the official QQ Bot Open Platform.

wit_bindgen::generate!({
    world: "notifier-plugin",
    path: "../../wit",
});

use exports::meridian::plugin::notifier::Guest as Notifier;
use exports::meridian::plugin::ui_actions::Guest as UiActions;
use meridian::plugin::{
    host_config, host_http, host_secrets,
    types::{HttpRequest, NotificationMessage, PluginError},
};
use serde_json::{Value, json};

struct QqBot;

fn error(code: &str, message: impl Into<String>, retryable: bool) -> PluginError {
    PluginError {
        code: code.to_owned(),
        message: message.into(),
        retryable,
    }
}

fn config() -> Value {
    serde_json::from_str(&host_config::get_config()).unwrap_or_default()
}

fn setting(key: &str) -> Option<String> {
    config()
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn secret(key: &str) -> Option<String> {
    host_secrets::get_secret(key)
        .ok()
        .flatten()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

fn request(
    method: &str,
    url: &str,
    headers: Vec<(String, String)>,
    body: Option<Value>,
) -> Result<(u16, Value), PluginError> {
    let response = host_http::send(&HttpRequest {
        method: method.to_owned(),
        url: url.to_owned(),
        headers,
        body: body.map(|value| value.to_string().into_bytes()),
        timeout_ms: Some(15_000),
    })
    .map_err(|e| error("QQ_HTTP_ERROR", e.message, true))?;
    let value = serde_json::from_slice(&response.body).unwrap_or(Value::Null);
    Ok((response.status, value))
}

fn server_message(body: &Value) -> String {
    body.get("message")
        .or_else(|| body.get("msg"))
        .or_else(|| body.get("code"))
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .map(|text| text.chars().take(180).collect())
        .unwrap_or_else(|| "QQ 开放平台没有返回错误说明".to_owned())
}

fn access_token(app_id: &str, client_secret: &str) -> Result<String, PluginError> {
    let (status, body) = request(
        "POST",
        "https://bots.qq.com/app/getAppAccessToken",
        vec![("content-type".to_owned(), "application/json".to_owned())],
        Some(json!({ "appId": app_id, "clientSecret": client_secret })),
    )?;
    if !(200..300).contains(&status) {
        return Err(error(
            "QQ_AUTH_FAILED",
            format!(
                "获取 QQ 机器人 access token 失败（HTTP {status}）：{}",
                server_message(&body)
            ),
            status >= 500 || status == 429,
        ));
    }
    body.get("access_token")
        .and_then(Value::as_str)
        .filter(|token| !token.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| {
            error(
                "QQ_AUTH_FAILED",
                "QQ 开放平台响应中没有 access_token",
                false,
            )
        })
}

fn send_message(text: &str) -> Result<(), PluginError> {
    let app_id = setting("app_id")
        .ok_or_else(|| error("NOT_CONFIGURED", "请先填写 QQ 机器人 AppID", false))?;
    let target = setting("target_id")
        .ok_or_else(|| error("NOT_CONFIGURED", "请先填写接收方 OpenID", false))?;
    let target_type = setting("target_type").unwrap_or_else(|| "user".to_owned());
    if target_type != "user" && target_type != "group" {
        return Err(error(
            "INVALID_CONFIG",
            "发送目标必须选择用户私聊或 QQ 群",
            false,
        ));
    }
    let client_secret = secret("client_secret")
        .ok_or_else(|| error("NOT_CONFIGURED", "请先填写 QQ 机器人 AppSecret", false))?;
    let token = access_token(&app_id, &client_secret)?;
    let endpoint = if target_type == "group" {
        format!("https://api.sgroup.qq.com/v2/groups/{target}/messages")
    } else {
        format!("https://api.sgroup.qq.com/v2/users/{target}/messages")
    };
    let (status, body) = request(
        "POST",
        &endpoint,
        vec![
            ("authorization".to_owned(), format!("QQBot {token}")),
            ("content-type".to_owned(), "application/json".to_owned()),
        ],
        Some(json!({ "content": text, "msg_type": 0 })),
    )?;
    if !(200..300).contains(&status) {
        return Err(error(
            "QQ_SEND_FAILED",
            format!(
                "QQ 消息发送失败（HTTP {status}）：{}",
                server_message(&body)
            ),
            status >= 500 || status == 429,
        ));
    }
    Ok(())
}

fn format_notification(msg: &NotificationMessage) -> String {
    let mut lines = Vec::new();
    if !msg.title.trim().is_empty() {
        lines.push(msg.title.trim().to_owned());
    }
    if !msg.topic.trim().is_empty() && !msg.topic.trim().eq_ignore_ascii_case(msg.title.trim()) {
        lines.push(format!("主题：{}", msg.topic.trim()));
    }
    if !msg.body.trim().is_empty() {
        lines.push(msg.body.trim().to_owned());
    }
    if lines.is_empty() {
        "Meridian 有一条新通知".to_owned()
    } else {
        lines.join("\n")
    }
}

impl Notifier for QqBot {
    fn deliver(msg: NotificationMessage) -> Result<(), PluginError> {
        send_message(&format_notification(&msg))
    }
}

impl UiActions for QqBot {
    fn handle_action(action_id: String, _payload_json: String) -> Result<String, PluginError> {
        match action_id.as_str() {
            "test_send" => {
                send_message("Meridian QQ 机器人通知测试成功。")?;
                Ok("测试消息已发送".to_owned())
            }
            other => Err(error(
                "UNKNOWN_ACTION",
                format!("不支持的操作：{other}"),
                false,
            )),
        }
    }
}

export!(QqBot);
