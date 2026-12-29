//! Extracts and normalizes season/episode coverage from Juying resource fields.

use serde_json::Value;

/// `(season, start_episode, end_episode)`; season 0 means "season not specified".
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EpisodeInfo {
    pub label: String,
    pub ranges: Vec<(u32, u32, u32)>,
    pub known: bool,
}

impl EpisodeInfo {
    pub fn unknown() -> Self {
        Self {
            label: "集数未标注".into(),
            ranges: Vec::new(),
            known: false,
        }
    }

    /// `None` means the resource does not declare enough information to tell.
    pub fn covers(&self, season: Option<u32>, episode: Option<u32>) -> Option<bool> {
        if !self.known {
            return None;
        }
        let seasons: Vec<u32> = self.ranges.iter().map(|r| r.0).collect();
        if let Some(want) = season
            && !seasons.contains(&want)
        {
            return Some(false);
        }
        if let Some(want) = episode {
            let target = season.or_else(|| seasons.first().copied()).unwrap_or(0);
            let matching: Vec<_> = self
                .ranges
                .iter()
                .filter(|r| r.0 == target || (target != 0 && r.0 == 0))
                .collect();
            if !matching.is_empty() && !matching.iter().any(|r| want >= r.1 && want <= r.2) {
                return Some(false);
            }
            if matching.is_empty() && season.is_some() {
                return Some(false);
            }
        }
        Some(true)
    }
}

pub fn from_resource(item: &Value, specs: &Value) -> EpisodeInfo {
    if let Some(info) = from_coverage(item).or_else(|| from_coverage(specs)) {
        return info;
    }
    let mut texts: Vec<String> = Vec::new();
    for value in [
        field_str(
            item,
            &[
                "detected_filename",
                "resource_description",
                "description",
                "title",
            ],
        ),
        field_str(
            item,
            &[
                "season_span",
                "episode_range",
                "episodes",
                "seasons",
            ],
        ),
    ] {
        if let Some(text) = value
            && !texts.iter().any(|t| t == &text)
        {
            texts.push(text);
        }
    }
    let mut combined = String::new();
    for key in ["season_span", "seasons"] {
        if let Some(part) = field_str(item, &[key]).or_else(|| field_str(specs, &[key])) {
            combined.push_str(&part);
            combined.push(' ');
            break;
        }
    }
    if let Some(part) = field_str(item, &["episode_range", "episodes"])
        .or_else(|| field_str(specs, &["episode_range", "episodes"]))
    {
        combined.push_str(&part);
    }
    if !combined.trim().is_empty() {
        texts.push(combined);
    }
    for text in &texts {
        let ranges = parse_text(text);
        if !ranges.is_empty() {
            return build(ranges);
        }
    }
    // No numeric coverage: use the site's own package classification when present.
    if let Some(kind) = field_str(item, &["package_kind", "package_kind_display"]) {
        let label = match kind.as_str() {
            "single_episode" => "单集",
            "episode_pack" => "多集合集",
            "season_pack" => "整季",
            "multi_season" => "多季合集",
            _ => return EpisodeInfo::unknown(),
        };
        return EpisodeInfo {
            label: format!("{label}（集数未标注）"),
            ranges: Vec::new(),
            known: false,
        };
    }
    EpisodeInfo::unknown()
}

fn field_str(value: &Value, keys: &[&str]) -> Option<String> {
    for key in keys {
        if let Some(s) = value.get(*key).and_then(Value::as_str) {
            let s = s.trim();
            if !s.is_empty() && !s.eq_ignore_ascii_case("null") {
                return Some(s.to_owned());
            }
        }
    }
    None
}

fn from_coverage(value: &Value) -> Option<EpisodeInfo> {
    let coverage = value
        .get("coverage")
        .or_else(|| value.get("package_coverage"))?;
    let map = coverage
        .get("verified")
        .or_else(|| coverage.get("observed"))
        .or_else(|| coverage.get("structured_claimed"))
        .or_else(|| coverage.get("claimed"))
        .and_then(Value::as_object)?;
    let mut ranges = Vec::new();
    for (season_key, episodes) in map {
        let season = season_key.parse::<u32>().unwrap_or(0);
        let Some(list) = episodes.as_array() else {
            continue;
        };
        let mut numbers: Vec<u32> = list
            .iter()
            .filter_map(Value::as_u64)
            .filter_map(|n| u32::try_from(n).ok())
            .collect();
        numbers.sort_unstable();
        numbers.dedup();
        let mut i = 0;
        while i < numbers.len() {
            let start = numbers[i];
            let mut end = start;
            while i + 1 < numbers.len() && numbers[i + 1] == end + 1 {
                i += 1;
                end = numbers[i];
            }
            ranges.push((season, start, end));
            i += 1;
        }
    }
    (!ranges.is_empty()).then(|| build(ranges))
}

fn parse_text(raw: &str) -> Vec<(u32, u32, u32)> {
    let text = raw.trim();
    let mut out = Vec::new();
    let mut consumed = vec![false; text.len()];

    // s1e01-s1e15, S01E01~S01E15, 1x01-1x15
    let re = regex_lite::Regex::new(concat!(
        r"(?:[sS](\d{1,2})[ ._-]*[eE]|(\d{1,2})[xX])(\d{1,3})",
        r"[ ._-]*(?:-|–|~|至)[ ._-]*",
        r"(?:[sS]\d{1,2}[ ._-]*[eE]|\d{1,2}[xX])?(\d{1,3})",
    ))
    .expect("static regex");
    for caps in re.captures_iter(text) {
        let m = caps.get(0).expect("match exists");
        let season = caps
            .get(1)
            .or_else(|| caps.get(2))
            .and_then(|m| m.as_str().parse::<u32>().ok())
            .unwrap_or(0);
        if let (Some(a), Some(b)) = (
            caps.get(3).and_then(|m| m.as_str().parse::<u32>().ok()),
            caps.get(4).and_then(|m| m.as_str().parse::<u32>().ok()),
        ) && a <= b
        {
            out.push((season, a, b));
            for i in m.start()..m.end() {
                consumed[i] = true;
            }
        }
    }

    let remainder: String = text
        .char_indices()
        .filter(|(i, _)| !consumed[*i])
        .map(|(_, ch)| ch)
        .collect();

    // Single episode: s01e05, 1x05, E05, 第05集
    let single = regex_lite::Regex::new(concat!(
        r"(?:[sS](\d{1,2})[ ._-]*[eE]|(\d{1,2})[xX]|[eE])(\d{1,3})",
        r"|第\s*(\d{1,3})\s*[集话話]",
    ))
    .expect("static regex");
    for caps in single.captures_iter(&remainder) {
        let season = caps
            .get(1)
            .or_else(|| caps.get(2))
            .and_then(|m| m.as_str().parse::<u32>().ok())
            .unwrap_or(0);
        let ep = caps
            .get(3)
            .or_else(|| caps.get(4))
            .and_then(|m| m.as_str().parse::<u32>().ok());
        if let Some(ep) = ep {
            out.push((season, ep, ep));
        }
    }

    // 第1季 1-15集 / 第01-24集 / 1-12集 / 全24集
    let range = regex_lite::Regex::new(concat!(
        r"(?:第\s*(\d{1,2})\s*季|[sS](\d{1,2}))?[^\d]{0,6}",
        r"(\d{1,3})\s*(?:-|–|~|至)\s*(\d{1,3})\s*集",
        r"|全\s*(\d{1,3})\s*集",
    ))
    .expect("static regex");
    for caps in range.captures_iter(text) {
        let season = caps
            .get(1)
            .or_else(|| caps.get(2))
            .and_then(|m| m.as_str().parse::<u32>().ok())
            .unwrap_or(0);
        if let (Some(a), Some(b)) = (
            caps.get(3).and_then(|m| m.as_str().parse::<u32>().ok()),
            caps.get(4).and_then(|m| m.as_str().parse::<u32>().ok()),
        ) && a <= b
        {
            out.push((season, a, b));
        }
        if let Some(total) = caps.get(5).and_then(|m| m.as_str().parse::<u32>().ok())
            && total > 0
        {
            out.push((season, 1, total));
        }
    }

    out.sort_unstable();
    out.dedup();
    out
}

fn build(mut ranges: Vec<(u32, u32, u32)>) -> EpisodeInfo {
    ranges.sort_unstable();
    ranges.dedup();
    let mut merged: Vec<(u32, u32, u32)> = Vec::new();
    for (season, start, end) in ranges {
        if let Some(last) = merged.last_mut()
            && last.0 == season
            && start <= last.2.saturating_add(1)
        {
            last.2 = last.2.max(end);
            continue;
        }
        merged.push((season, start, end));
    }
    let mut by_season: Vec<(u32, Vec<(u32, u32)>)> = Vec::new();
    for &(season, start, end) in &merged {
        if let Some(entry) = by_season.iter_mut().find(|(s, _)| *s == season) {
            entry.1.push((start, end));
        } else {
            by_season.push((season, vec![(start, end)]));
        }
    }
    let mut parts = Vec::new();
    for (season, list) in &by_season {
        let episodes: Vec<String> = list
            .iter()
            .map(|(a, b)| {
                if a == b {
                    format!("E{a:02}")
                } else {
                    format!("E{a:02}–E{b:02}")
                }
            })
            .collect();
        let prefix = if *season == 0 {
            String::new()
        } else {
            format!("S{season:02} ")
        };
        parts.push(format!("{prefix}{}", episodes.join("、")));
    }
    let label = if by_season.len() > 3 {
        format!("{} 等{}季", parts[..3].join(" / "), by_season.len())
    } else {
        parts.join(" / ")
    };
    EpisodeInfo {
        label,
        ranges: merged,
        known: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn formats_sxxexx_ranges() {
        for raw in ["s1e01-s1e15", "S01E01~S01E15", "1x01-1x15", "第1季 1-15集"] {
            let item = json!({ "description": raw });
            let info = from_resource(&item, &json!({}));
            assert_eq!(info.label, "S01 E01–E15", "for {raw}");
            assert_eq!(info.covers(Some(1), Some(10)), Some(true));
            assert_eq!(info.covers(Some(1), Some(16)), Some(false));
            assert_eq!(info.covers(Some(2), None), Some(false));
        }
    }

    #[test]
    fn reads_coverage_and_single_episodes() {
        let item = json!({
            "coverage": {
                "verified": { "2": [1, 2, 3, 5, 6] }
            }
        });
        let info = from_resource(&item, &json!({}));
        assert_eq!(info.label, "S02 E01–E03、E05–E06");
        assert_eq!(info.covers(Some(2), Some(4)), Some(false));
        assert_eq!(info.covers(Some(2), Some(5)), Some(true));

        let single: Value = json!({ "detected_filename": "Show.S03E08.1080p.mkv" });
        let info = from_resource(&single, &json!({}));
        assert_eq!(info.label, "S03 E08");
    }

    #[test]
    fn marks_missing_episode_info() {
        let info = from_resource(&json!({ "description": "4K 高码率" }), &json!({}));
        assert_eq!(info.label, "集数未标注");
        assert!(!info.known);
        assert_eq!(info.covers(Some(1), Some(1)), None);
    }
}
