//! Filename parsing and subtitle ranking. Host-independent so it unit-tests locally.
//!
//! Meridian's `search-subtitles` gives us the media identity and the file name,
//! but no duration. The file name is enough: release group + source + resolution
//! + season/episode identify the exact release a subtitle was timed for.

#[derive(Debug, Default, PartialEq)]
pub struct ReleaseInfo {
    pub group: Option<String>,
    pub source: Option<String>, // bluray / web-dl / webrip / hdtv / dvdrip / remux
    pub resolution: Option<String>, // 2160p / 1080p / 720p / 480p
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub year: Option<u16>,
}

fn lower(s: &str) -> String {
    s.to_ascii_lowercase()
}

/// Strip extension and bracketed tags like `[简繁英字幕]` / `(2022)`.
fn stem(name: &str) -> String {
    let base = name.rsplit('/').next().unwrap_or(name);
    let base = match base.rfind('.') {
        Some(i) if i > 0 && base.len() - i <= 5 => &base[..i],
        _ => base,
    };
    let mut out = String::new();
    let mut depth = 0i32;
    for c in base.chars() {
        match c {
            '[' | '【' => depth += 1,
            ']' | '】' => depth = (depth - 1).max(0),
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

pub fn parse_release(name: &str) -> ReleaseInfo {
    let s = stem(name);
    let low = lower(&s);
    let mut info = ReleaseInfo::default();

    // Release group: text after the last '-' that looks like a group tag
    // (alphanumeric, 2..=20 chars, not a codec/audio token).
    if let Some(i) = s.rfind('-') {
        let tail = s[i + 1..].trim();
        let tail_low = lower(tail);
        const NOT_GROUP: &[&str] = &[
            "dl", "rip", "hd", "ma", "atmos", "truehd", "dts", "x264", "x265", "h264", "h265",
            "hevc", "avc", "aac", "ac3", "ddp", "dd", "flac", "10bit", "proper", "repack",
        ];
        if tail.len() >= 2
            && tail.len() <= 20
            && tail.chars().all(|c| c.is_ascii_alphanumeric())
            && !NOT_GROUP.contains(&tail_low.as_str())
        {
            info.group = Some(tail_low);
        }
    }

    for (needle, label) in [
        ("remux", "remux"),
        ("bluray", "bluray"),
        ("blu-ray", "bluray"),
        ("bdrip", "bluray"),
        ("web-dl", "web-dl"),
        ("webdl", "web-dl"),
        ("webrip", "webrip"),
        ("web-rip", "webrip"),
        ("hdtv", "hdtv"),
        ("dvdrip", "dvdrip"),
        ("hdrip", "hdrip"),
    ] {
        if low.contains(needle) {
            info.source = Some(label.into());
            break;
        }
    }

    for res in ["2160p", "1080p", "720p", "480p", "4k"] {
        if low.contains(res) {
            info.resolution = Some(if res == "4k" {
                "2160p".into()
            } else {
                res.into()
            });
            break;
        }
    }

    // SxxExx
    let bytes = low.as_bytes();
    for i in 0..bytes.len().saturating_sub(5) {
        if bytes[i] == b's'
            && bytes[i + 1].is_ascii_digit()
            && bytes[i + 2].is_ascii_digit()
            && bytes[i + 3] == b'e'
            && bytes[i + 4].is_ascii_digit()
            && bytes[i + 5].is_ascii_digit()
        {
            info.season = low[i + 1..i + 3].parse().ok();
            info.episode = low[i + 4..i + 6].parse().ok();
            break;
        }
    }

    // Year: first plausible 19xx/20xx token.
    for tok in low.split(|c: char| !c.is_ascii_digit()) {
        if tok.len() == 4
            && let Ok(y) = tok.parse::<u16>()
            && (1930..=2035).contains(&y)
        {
            info.year = Some(y);
            break;
        }
    }
    info
}

#[derive(Debug, Clone)]
pub struct Candidate {
    pub id: String,
    pub release_name: String,
    pub file_name: String,
    pub language: String,
    pub format: String,
    pub downloads: u64,
    pub rating: f32,
    pub download_url: String,
}

/// Score a subtitle candidate against the file being played.
/// Higher is better; `None` means hard mismatch (wrong episode).
pub fn score(file: &ReleaseInfo, cand: &Candidate) -> Option<(f32, Vec<&'static str>)> {
    let sub = parse_release(&cand.release_name);
    let sub_file = parse_release(&cand.file_name);

    // Episode must agree when both sides state it.
    if let (Some(fs), Some(fe)) = (file.season, file.episode) {
        let (ss, se) = (
            sub.season.or(sub_file.season),
            sub.episode.or(sub_file.episode),
        );
        if let (Some(ss), Some(se)) = (ss, se)
            && (ss != fs || se != fe)
        {
            return None;
        }
    }

    let mut s = 0.0f32;
    let mut tags = Vec::new();

    let cand_group = sub.group.clone().or(sub_file.group);
    if let (Some(fg), Some(cg)) = (&file.group, &cand_group)
        && fg == cg
    {
        s += 50.0;
        tags.push("同发布组");
    }
    let cand_source = sub.source.clone().or(sub_file.source);
    if let (Some(fs), Some(cs)) = (&file.source, &cand_source) {
        if fs == cs {
            s += 20.0;
            tags.push("同片源");
        } else if (fs == "remux" && cs == "bluray") || (fs == "bluray" && cs == "remux") {
            s += 12.0; // same disc, usually same timing
            tags.push("同盘源");
        }
    }
    let cand_res = sub.resolution.clone().or(sub_file.resolution);
    if let (Some(fr), Some(cr)) = (&file.resolution, &cand_res)
        && fr == cr
    {
        s += 8.0;
    }
    if file.season.is_some() && sub.season == file.season && sub.episode == file.episode {
        s += 10.0;
    }
    // Popularity as tie-breaker, capped so it never beats an exact match.
    s += ((cand.downloads as f32 + 1.0).log10() * 2.0).min(10.0);
    s += cand.rating.min(10.0) * 0.3;
    if cand.format.eq_ignore_ascii_case("srt") {
        s += 2.0; // movable/resizable everywhere; ASS positions are baked in
    }
    if s >= 68.0 {
        tags.insert(0, "对版");
    }
    Some((s, tags))
}

pub fn rank(
    file: &ReleaseInfo,
    mut cands: Vec<Candidate>,
    limit: usize,
) -> Vec<(Candidate, f32, Vec<&'static str>)> {
    let mut scored: Vec<_> = cands
        .drain(..)
        .filter_map(|c| score(file, &c).map(|(s, t)| (c, s, t)))
        .collect();
    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    scored.truncate(limit);
    scored
}

/// Percent-encode a search query for the OpenSubtitles legacy REST path.
pub fn encode_query(q: &str) -> String {
    let mut out = String::new();
    for b in q.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Encode a value the way api.opensubtitles.com canonicalizes it.
/// The API 301-redirects any non-canonical URL (params unsorted, values
/// not lowercased, spaces as %20), and the host HTTP client does not
/// follow redirects, so requests must be canonical from the start.
pub fn encode_canonical(v: &str) -> String {
    let mut out = String::new();
    for b in v.to_lowercase().bytes() {
        match b {
            b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02x}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cand(release: &str, downloads: u64) -> Candidate {
        Candidate {
            id: "1".into(),
            release_name: release.into(),
            file_name: format!("{release}.srt"),
            language: "chi".into(),
            format: "srt".into(),
            downloads,
            rating: 8.0,
            download_url: "https://dl.opensubtitles.org/x.gz".into(),
        }
    }

    #[test]
    fn parses_group_source_resolution() {
        let i = parse_release("Gods.Crooked.Lines.2022.Bluray.1080p.TrueHD5.1.x264-DreamHD.mkv");
        assert_eq!(i.group.as_deref(), Some("dreamhd"));
        assert_eq!(i.source.as_deref(), Some("bluray"));
        assert_eq!(i.resolution.as_deref(), Some("1080p"));
        assert_eq!(i.year, Some(2022));
    }

    #[test]
    fn web_dl_is_not_a_group() {
        let i = parse_release("Movie.2024.2160p.NF.WEB-DL.DDP5.1.DV.H.265.mkv");
        assert_eq!(i.group, None);
        assert_eq!(i.source.as_deref(), Some("web-dl"));
        assert_eq!(i.resolution.as_deref(), Some("2160p"));
    }

    #[test]
    fn exact_group_beats_popular_wrong_version() {
        let file = parse_release("The.Matrix.1999.BluRay.1080p.x264-HDTime.mkv");
        let ranked = rank(
            &file,
            vec![
                cand("The.Matrix.1999.BluRay.x264.DTS.MINBD1080P-CMCT", 49537),
                cand(
                    "The.Matrix.1999.BluRay.1080p.x264-10bit.TrueHD-HDTime",
                    4262,
                ),
            ],
            10,
        );
        assert!(ranked[0].0.release_name.contains("HDTime"));
        assert!(ranked[0].2.contains(&"对版"));
    }

    #[test]
    fn wrong_episode_filtered() {
        let file = parse_release("Show.S01E05.1080p.WEB-DL.mkv");
        assert!(score(&file, &cand("Show.S01E06.1080p.WEB-DL", 100)).is_none());
        assert!(score(&file, &cand("Show.S01E05.1080p.WEB-DL", 100)).is_some());
    }

    #[test]
    fn canonical_encoding_matches_opensubtitles() {
        assert_eq!(encode_canonical("Dune Part Two"), "dune+part+two");
        assert_eq!(encode_canonical("zh-CN"), "zh-cn");
        assert_eq!(encode_canonical("沙丘"), "%e6%b2%99%e4%b8%98");
    }

    #[test]
    fn chinese_bracket_tags_ignored() {
        let i = parse_release(
            "上帝的笔误[简繁英字幕].Gods.Crooked.Lines.2022.Bluray.1080p.x264-DreamHD.mkv",
        );
        assert_eq!(i.group.as_deref(), Some("dreamhd"));
    }
}
