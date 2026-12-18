//! Pure logic for the drive check-in plugin: SHA-1 (for the 115 token),
//! credential parsing, calendar math and the daily random plan.
//! Everything here is host-independent and unit-tested on the native target.

/// SHA-1 of `data`, lowercase hex. Implemented locally because the plugin
/// workspace only carries wit-bindgen and serde.
pub fn sha1_hex(data: &[u8]) -> String {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h[0], h[1], h[2], h[3], h[4]);
        for (i, &word) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A827999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let tmp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(word);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = tmp;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }
    h.iter().map(|x| format!("{x:08x}")).collect()
}

/// The 115 points-sign token: sha1("{user_id}-Points_Sign@#115-{unix}").
pub fn points_token(user_id: &str, unix_secs: u64) -> String {
    sha1_hex(format!("{user_id}-Points_Sign@#115-{unix_secs}").as_bytes())
}

/// Extracts the user id from a 115 cookie's `UID=<uid>_<ssoent>_<issued>` pair.
pub fn uid_from_cookie(cookie: &str) -> Option<String> {
    for pair in cookie.split(';') {
        let pair = pair.trim();
        if let Some(value) = pair.strip_prefix("UID=") {
            let uid = value.split('_').next().unwrap_or("");
            if !uid.is_empty() && uid.chars().all(|c| c.is_ascii_digit()) {
                return Some(uid.to_owned());
            }
        }
    }
    None
}

/// Maps a 115 cookie's ssoent (the middle part of `UID=<uid>_<ssoent>_...`)
/// to the `{app}` path segment the points-sign API expects, so the user
/// never has to pick a login channel by hand and get it wrong. The table
/// follows p115client's AVAILABLE_APPS. `A1` is the web login, which the
/// points API rejects; it maps to "web" so the caller can say so plainly.
pub fn app_from_cookie(cookie: &str) -> Option<&'static str> {
    for pair in cookie.split(';') {
        let pair = pair.trim();
        if let Some(value) = pair.strip_prefix("UID=") {
            let ssoent = value.split('_').nth(1)?;
            return Some(match ssoent {
                "A1" => "web",
                "D1" => "ios",
                "D3" => "115ios",
                "F1" => "android",
                "F3" => "115android",
                "H1" => "ipad",
                "H3" => "115ipad",
                "I1" => "tv",
                "I2" => "apple_tv",
                "M1" => "qandriod",
                "N1" => "qios",
                "O1" => "qipad",
                "P1" => "os_windows",
                "P2" => "os_mac",
                "P3" => "os_linux",
                "P7" => "os_harmony",
                "R1" => "wechatmini",
                "R2" => "alipaymini",
                "S1" => "harmony",
                "S2" => "qharmony",
                _ => return None,
            });
        }
    }
    None
}

/// Pulls `kps`, `sign` and `vcode` out of whatever the user pasted: a full
/// captured drive-m URL, a bare query string, or `kps=..&sign=..&vcode=..`.
/// Values are returned exactly as pasted (still percent-encoded if they were).
pub fn quark_params(pasted: &str) -> Option<(String, String, String)> {
    let query = pasted.split('?').nth(1).unwrap_or(pasted);
    let mut found: [Option<String>; 3] = [None, None, None];
    for pair in query.split('&') {
        let mut it = pair.splitn(2, '=');
        let (Some(key), Some(value)) = (it.next(), it.next()) else {
            continue;
        };
        let value = value.trim().trim_matches('"').trim();
        if value.is_empty() {
            continue;
        }
        match key.trim() {
            "kps" => found[0] = Some(value.to_owned()),
            "sign" => found[1] = Some(value.to_owned()),
            "vcode" => found[2] = Some(value.to_owned()),
            _ => {}
        }
    }
    match found {
        [Some(kps), Some(sign), Some(vcode)] => Some((kps, sign, vcode)),
        _ => None,
    }
}

/// Percent-encodes a query value, leaving existing `%XX` escapes untouched so
/// a pasted captured URL is not double-encoded.
pub fn encode_query_value(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for &byte in value.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'%' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// Local calendar/clock parts for a unix timestamp at a fixed UTC offset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalTime {
    pub date: String, // YYYY-MM-DD
    pub minute_of_day: u32,
}

pub fn local_time(unix_secs: u64, utc_offset_hours: i64) -> LocalTime {
    let shifted = unix_secs as i64 + utc_offset_hours * 3600;
    let days = shifted.div_euclid(86_400);
    let secs_of_day = shifted.rem_euclid(86_400);
    // Civil-from-days (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };
    LocalTime {
        date: format!("{year:04}-{month:02}-{day:02}"),
        minute_of_day: (secs_of_day / 60) as u32,
    }
}

/// Small deterministic RNG (xorshift64*); seeded from the clock and a
/// persisted counter by the caller. Good enough for picking a minute.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(if seed == 0 { 0x9E3779B97F4A7C15 } else { seed })
    }

    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545F4914F6CDD1D)
    }

    /// Uniform in `lo..=hi` (inclusive). Requires lo <= hi.
    pub fn range(&mut self, lo: u32, hi: u32) -> u32 {
        if hi <= lo {
            return lo;
        }
        lo + (self.next_u64() % u64::from(hi - lo + 1)) as u32
    }

    pub fn chance_percent(&mut self, percent: u32) -> bool {
        percent > 0 && self.range(1, 100) <= percent
    }
}

/// One day's random plan: each drive gets its own target minute inside the
/// window, kept at least `min_gap_minutes` apart so the two sign-ins never
/// land back to back, plus an optional deliberate skip for the whole day.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DayPlan {
    pub target_115: u32,
    pub target_quark: u32,
    pub skip_today: bool,
}

pub fn make_plan(
    rng: &mut Rng,
    window_start_min: u32,
    window_end_min: u32,
    min_gap_minutes: u32,
    skip_percent: u32,
) -> DayPlan {
    let start = window_start_min.min(1439);
    let end = window_end_min.clamp(start, 1439);
    let first = rng.range(start, end);
    // Second target: anywhere in the window at least min_gap away from the
    // first; fall back to the far end of the window if it is too narrow.
    let mut second = rng.range(start, end);
    for _ in 0..16 {
        if first.abs_diff(second) >= min_gap_minutes {
            break;
        }
        second = rng.range(start, end);
    }
    if first.abs_diff(second) < min_gap_minutes {
        second = if first - start >= end - first {
            start
        } else {
            end
        };
    }
    // Randomise which drive goes first.
    let (target_115, target_quark) = if rng.chance_percent(50) {
        (first, second)
    } else {
        (second, first)
    };
    DayPlan {
        target_115,
        target_quark,
        skip_today: rng.chance_percent(skip_percent),
    }
}

pub fn fmt_minute(minute_of_day: u32) -> String {
    format!("{:02}:{:02}", minute_of_day / 60, minute_of_day % 60)
}

pub fn fmt_bytes(bytes: u64) -> String {
    const MB: u64 = 1024 * 1024;
    if bytes >= MB {
        format!("{:.1} MB", bytes as f64 / MB as f64)
    } else if bytes >= 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha1_known_vectors() {
        assert_eq!(sha1_hex(b"abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(sha1_hex(b""), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
        assert_eq!(
            sha1_hex(b"The quick brown fox jumps over the lazy dog"),
            "2fd4e1c67a2d28fced849ee1bb76e7391b93eb12"
        );
    }

    #[test]
    fn uid_parsing() {
        assert_eq!(
            uid_from_cookie("CID=x; UID=12345678_A1_1700000000; SEID=y").as_deref(),
            Some("12345678")
        );
        assert_eq!(uid_from_cookie("CID=x; SEID=y"), None);
    }

    #[test]
    fn app_from_cookie_maps_ssoent() {
        // I2 is the Apple TV login shown in Meridian's account pool.
        assert_eq!(
            app_from_cookie("UID=7906050_I2_1700000000; CID=x"),
            Some("apple_tv")
        );
        assert_eq!(
            app_from_cookie("CID=x; UID=123_R2_1700000000"),
            Some("alipaymini")
        );
        assert_eq!(app_from_cookie("UID=123_A1_1700000000"), Some("web"));
        assert_eq!(app_from_cookie("UID=123_Z9_1700000000"), None);
        assert_eq!(app_from_cookie("CID=x; SEID=y"), None);
    }

    #[test]
    fn quark_params_from_url_and_bare() {
        let url = "https://drive-m.quark.cn/1/clouddrive/act/growth/reward?pr=ucpro&fr=android&kps=abc%2Fdef&sign=s123&vcode=v456";
        assert_eq!(
            quark_params(url),
            Some(("abc%2Fdef".into(), "s123".into(), "v456".into()))
        );
        assert_eq!(
            quark_params("kps=a&sign=b&vcode=c"),
            Some(("a".into(), "b".into(), "c".into()))
        );
        assert_eq!(quark_params("kps=a&sign=b"), None);
    }

    #[test]
    fn local_time_beijing() {
        // 2026-12-18 07:32 Asia/Shanghai == 2026-12-17 23:32 UTC.
        let t = local_time(1_797_550_320, 8);
        assert_eq!(t.date, "2026-12-18");
        assert_eq!(t.minute_of_day, 7 * 60 + 32);
    }

    #[test]
    fn plan_stays_in_window_with_gap() {
        for seed in 1..200u64 {
            let mut rng = Rng::new(seed.wrapping_mul(0x1234_5678_9abc));
            let plan = make_plan(&mut rng, 7 * 60, 11 * 60, 20, 0);
            for target in [plan.target_115, plan.target_quark] {
                assert!((7 * 60..=11 * 60).contains(&target));
            }
            assert!(plan.target_115.abs_diff(plan.target_quark) >= 20);
            assert!(!plan.skip_today);
        }
    }
}
