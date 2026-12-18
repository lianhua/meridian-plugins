//! 网盘签到: daily check-in for 115 (points) and Quark (storage), at a
//! random minute inside a configurable morning window, each drive at its
//! own time so it never looks like a cron job firing on the dot.
//!
//! Credentials live in Meridian's encrypted vault via `secret_input` fields:
//! a non-web 115 cookie (mini-program / app login; web cookies are rejected
//! by the points API) and Quark's captured `kps`/`sign`/`vcode` parameters.

#[cfg(any(test, target_arch = "wasm32"))]
#[cfg_attr(test, allow(dead_code))]
mod checkin;

#[cfg(target_arch = "wasm32")]
mod guest {
    wit_bindgen::generate!({ world: "task-ui-plugin", path: "../../wit" });

    use std::hash::{BuildHasher, Hasher, RandomState};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use exports::meridian::plugin::{task::Guest as Task, ui_actions::Guest as UiActions};
    use meridian::plugin::{
        host_config, host_http, host_kv, host_log, host_secrets,
        types::{HttpRequest, PluginError},
    };
    use serde_json::{Value, json};

    use super::checkin;

    struct Checkin;

    fn err(code: &str, message: impl Into<String>) -> PluginError {
        PluginError {
            code: code.to_owned(),
            message: message.into(),
            retryable: false,
        }
    }

    // ---------- settings ----------

    fn config() -> Value {
        serde_json::from_str(&host_config::get_config()).unwrap_or_default()
    }

    fn setting_str(cfg: &Value, key: &str) -> Option<String> {
        cfg.get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    }

    fn setting_bool(cfg: &Value, key: &str, default: bool) -> bool {
        cfg.get(key).and_then(Value::as_bool).unwrap_or(default)
    }

    fn setting_num(cfg: &Value, key: &str, default: i64) -> i64 {
        cfg.get(key)
            .and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)))
            .unwrap_or(default)
    }

    fn secret(name: &str) -> Option<String> {
        host_secrets::get_secret(name)
            .ok()
            .flatten()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
    }

    // ---------- clock & randomness ----------

    fn now_unix() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    }

    fn rng() -> checkin::Rng {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0);
        let mut hasher = RandomState::new().build_hasher();
        hasher.write_u64(nanos);
        // A persisted counter keeps seeds apart even if the host clock is coarse.
        let counter = host_kv::get("rng-counter")
            .ok()
            .flatten()
            .and_then(|b| String::from_utf8(b).ok())
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0)
            .wrapping_add(1);
        let _ = host_kv::set("rng-counter", counter.to_string().as_bytes());
        checkin::Rng::new(hasher.finish() ^ counter.wrapping_mul(0x9E3779B97F4A7C15))
    }

    // ---------- HTTP ----------

    fn http(
        method: &str,
        url: String,
        headers: Vec<(String, String)>,
        body: Option<Vec<u8>>,
    ) -> Result<(u16, Value), String> {
        let resp = host_http::send(&HttpRequest {
            method: method.to_owned(),
            url,
            headers,
            body,
            timeout_ms: Some(15_000),
        })
        .map_err(|e| e.message)?;
        let value: Value = serde_json::from_slice(&resp.body).unwrap_or_default();
        Ok((resp.status, value))
    }

    fn server_message(v: &Value) -> String {
        for key in ["message", "error", "msg"] {
            if let Some(s) = v.get(key).and_then(Value::as_str)
                && !s.is_empty()
            {
                return s.chars().take(80).collect();
            }
        }
        "服务器没有说明原因".to_owned()
    }

    fn truthy(v: Option<&Value>) -> bool {
        match v {
            Some(Value::Bool(b)) => *b,
            Some(Value::Number(n)) => n.as_i64().is_some_and(|i| i != 0),
            Some(Value::String(s)) => s == "1" || s.eq_ignore_ascii_case("true"),
            _ => false,
        }
    }

    // ---------- 115 ----------

    /// Returns a human-readable result line; `sign` false only queries status.
    fn checkin_115(cfg: &Value, sign: bool) -> String {
        let Some(cookie) = secret("cookie_115") else {
            return "115：还没填 cookie（设置里填小程序/App 端登录的 cookie，网页端的不行）"
                .to_owned();
        };
        let Some(uid) = checkin::uid_from_cookie(&cookie) else {
            return "115：cookie 里找不到 UID，检查是不是填全了（要含 UID/CID/KID/SEID）"
                .to_owned();
        };
        // The cookie itself says which client it came from (UID's ssoent);
        // trust that over the manual setting so a mismatched channel pick
        // can never break sign-in. The setting is only a fallback.
        let app = match checkin::app_from_cookie(&cookie) {
            Some("web") => {
                return "115：这是网页端登录的 cookie，积分签到接口不认。要用小程序/App 端扫码登录拿到的 cookie".to_owned();
            }
            Some(app) => app.to_owned(),
            None => setting_str(cfg, "app_115")
                .filter(|a| a != "auto")
                .unwrap_or_else(|| "alipaymini".to_owned()),
        };
        let url = format!("https://proapi.115.com/{app}/2.0/user/points_sign");
        let headers = vec![
            ("cookie".to_owned(), cookie),
            (
                "user-agent".to_owned(),
                "Mozilla/5.0 (Linux; Android 13) AppleWebKit/537.36".to_owned(),
            ),
            ("accept".to_owned(), "application/json".to_owned()),
        ];
        let (status, body) = match http("GET", url.clone(), headers.clone(), None) {
            Ok(r) => r,
            Err(e) => return format!("115：查状态失败（{e}）"),
        };
        if truthy(body.pointer("/data/is_sign_today")) {
            let days = body
                .pointer("/data/continuous_day")
                .and_then(Value::as_u64)
                .map(|d| format!("，已连签 {d} 天"))
                .unwrap_or_default();
            return format!("115：今天已经签过了{days}");
        }
        if !sign {
            return if body.get("data").is_some() {
                "115：今天还没签".to_owned()
            } else {
                format!(
                    "115：查不到状态（HTTP {status}，{}）。多半是 cookie 不是小程序/App 端的，或已失效",
                    server_message(&body)
                )
            };
        }
        // 115 rate-limits hard (about 2 req/s); keep the two calls apart.
        std::thread::sleep(Duration::from_millis(1200));
        let ts = now_unix();
        let form = format!("token={}&token_time={ts}", checkin::points_token(&uid, ts));
        let mut post_headers = headers;
        post_headers.push((
            "content-type".to_owned(),
            "application/x-www-form-urlencoded".to_owned(),
        ));
        match http("POST", url, post_headers, Some(form.into_bytes())) {
            Ok((_, body)) if truthy(body.get("state")) => {
                let points = body
                    .pointer("/data/points_num")
                    .and_then(Value::as_u64)
                    .map(|p| format!("，+{p} 积分"))
                    .unwrap_or_default();
                let days = body
                    .pointer("/data/continuous_day")
                    .and_then(Value::as_u64)
                    .map(|d| format!("，连签 {d} 天"))
                    .unwrap_or_default();
                format!("115：签到成功{points}{days}")
            }
            Ok((status, body)) => format!(
                "115：签到失败（HTTP {status}，{}）。cookie 可能已失效，重新拿一份填上",
                server_message(&body)
            ),
            Err(e) => format!("115：签到请求失败（{e}）"),
        }
    }

    // ---------- Quark ----------

    fn checkin_quark(sign: bool) -> String {
        let Some(pasted) = secret("quark_params") else {
            return "夸克：还没填抓包参数（设置里粘贴含 kps/sign/vcode 的链接或参数串）".to_owned();
        };
        let Some((kps, sign_param, vcode)) = checkin::quark_params(&pasted) else {
            return "夸克：参数里缺 kps/sign/vcode，检查粘贴的内容".to_owned();
        };
        let query = format!(
            "pr=ucpro&fr=android&kps={}&sign={}&vcode={}",
            checkin::encode_query_value(&kps),
            checkin::encode_query_value(&sign_param),
            checkin::encode_query_value(&vcode)
        );
        let headers = vec![("accept".to_owned(), "application/json".to_owned())];
        let info_url =
            format!("https://drive-m.quark.cn/1/clouddrive/capacity/growth/info?{query}");
        let (status, body) = match http("GET", info_url, headers.clone(), None) {
            Ok(r) => r,
            Err(e) => return format!("夸克：查状态失败（{e}）"),
        };
        let cap_sign = body.pointer("/data/cap_sign");
        if cap_sign.is_none() {
            return format!(
                "夸克：查不到状态（HTTP {status}，{}）。抓包参数可能已过期（约两个月），重新抓一次",
                server_message(&body)
            );
        }
        if truthy(cap_sign.and_then(|c| c.get("sign_daily"))) {
            let reward = cap_sign
                .and_then(|c| c.get("sign_daily_reward"))
                .and_then(Value::as_u64)
                .map(|b| format!("，今日 +{}", checkin::fmt_bytes(b)))
                .unwrap_or_default();
            return format!("夸克：今天已经签过了{reward}");
        }
        if !sign {
            return "夸克：今天还没签".to_owned();
        }
        std::thread::sleep(Duration::from_millis(800));
        let sign_url =
            format!("https://drive-m.quark.cn/1/clouddrive/capacity/growth/sign?{query}");
        let mut post_headers = headers;
        post_headers.push(("content-type".to_owned(), "application/json".to_owned()));
        match http(
            "POST",
            sign_url,
            post_headers,
            Some(br#"{"sign_cyclic":true}"#.to_vec()),
        ) {
            Ok((_, body)) => match body
                .pointer("/data/sign_daily_reward")
                .and_then(Value::as_u64)
            {
                Some(reward) => format!("夸克：签到成功，+{}", checkin::fmt_bytes(reward)),
                None => format!(
                    "夸克：签到失败（{}）。抓包参数可能已过期，重新抓一次",
                    server_message(&body)
                ),
            },
            Err(e) => format!("夸克：签到请求失败（{e}）"),
        }
    }

    // ---------- daily plan ----------

    fn plan_key(date: &str) -> String {
        format!("plan:{date}")
    }

    fn load_or_make_plan(cfg: &Value, date: &str) -> Value {
        if let Some(bytes) = host_kv::get(&plan_key(date)).ok().flatten()
            && let Ok(plan) = serde_json::from_slice::<Value>(&bytes)
        {
            return plan;
        }
        let start_hour = setting_num(cfg, "window_start_hour", 7).clamp(0, 23) as u32;
        let end_hour = setting_num(cfg, "window_end_hour", 11).clamp(0, 23) as u32;
        let skip_percent = setting_num(cfg, "skip_percent", 0).clamp(0, 50) as u32;
        let plan = checkin::make_plan(
            &mut rng(),
            start_hour * 60,
            end_hour * 60 + 59,
            20,
            skip_percent,
        );
        let value = json!({
            "target_115": plan.target_115,
            "target_quark": plan.target_quark,
            "skip_today": plan.skip_today,
            "done_115": false,
            "done_quark": false,
            "last_result": "",
        });
        save_plan(date, &value);
        value
    }

    fn save_plan(date: &str, plan: &Value) {
        let _ = host_kv::set(&plan_key(date), plan.to_string().as_bytes());
    }

    fn local_now(cfg: &Value) -> checkin::LocalTime {
        let offset = setting_num(cfg, "utc_offset_hours", 8).clamp(-12, 14);
        checkin::local_time(now_unix(), offset)
    }

    fn run_due(manual: bool) -> String {
        let cfg = config();
        let now = local_now(&cfg);
        let mut plan = load_or_make_plan(&cfg, &now.date);
        let enable_115 = setting_bool(&cfg, "enable_115", true);
        let enable_quark = setting_bool(&cfg, "enable_quark", true);

        if !manual && truthy(plan.get("skip_today")) {
            return format!("{} 按随机漏签设置，今天跳过", now.date);
        }

        let mut lines: Vec<String> = Vec::new();
        // (enabled, done key, target key, label)
        let jobs = [
            (enable_115, "done_115", "target_115"),
            (enable_quark, "done_quark", "target_quark"),
        ];
        for (enabled, done_key, target_key) in jobs {
            if !enabled || truthy(plan.get(done_key)) {
                continue;
            }
            let target = plan.get(target_key).and_then(Value::as_u64).unwrap_or(0) as u32;
            if !manual && now.minute_of_day < target {
                lines.push(format!(
                    "计划 {} 签{}",
                    checkin::fmt_minute(target),
                    if done_key == "done_115" {
                        "115"
                    } else {
                        "夸克"
                    }
                ));
                continue;
            }
            let line = if done_key == "done_115" {
                checkin_115(&cfg, true)
            } else {
                checkin_quark(true)
            };
            // Only mark done on a clear outcome; failures retry next wake-up.
            if line.contains("签到成功") || line.contains("已经签过了") {
                plan[done_key] = json!(true);
            }
            lines.push(line);
        }
        if lines.is_empty() {
            lines.push("今天都签完了".to_owned());
        }
        let result = lines.join("；");
        plan["last_result"] = json!(result);
        save_plan(&now.date, &plan);
        host_log::log("info", &format!("网盘签到：{result}"));
        result
    }

    fn status() -> String {
        let cfg = config();
        let now = local_now(&cfg);
        let plan = load_or_make_plan(&cfg, &now.date);
        let mut lines = vec![format!(
            "{} 计划：115 {} / 夸克 {}{}",
            now.date,
            checkin::fmt_minute(plan.get("target_115").and_then(Value::as_u64).unwrap_or(0) as u32),
            checkin::fmt_minute(
                plan.get("target_quark")
                    .and_then(Value::as_u64)
                    .unwrap_or(0) as u32
            ),
            if truthy(plan.get("skip_today")) {
                "（今天随机漏签）"
            } else {
                ""
            }
        )];
        if setting_bool(&cfg, "enable_115", true) {
            lines.push(checkin_115(&cfg, false));
        }
        if setting_bool(&cfg, "enable_quark", true) {
            lines.push(checkin_quark(false));
        }
        lines.join("\n")
    }

    impl UiActions for Checkin {
        fn handle_action(action_id: String, _payload_json: String) -> Result<String, PluginError> {
            match action_id.as_str() {
                "checkin_now" => Ok(run_due(true)),
                "status" => Ok(status()),
                other => Err(err("UNKNOWN_ACTION", format!("不支持的操作：{other}"))),
            }
        }
    }

    impl Task for Checkin {
        fn run_scheduled(_trigger_kind: String) -> Result<String, PluginError> {
            Ok(run_due(false))
        }
    }

    export!(Checkin);
}
