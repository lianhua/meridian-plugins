use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashSet;

pub struct Category {
    pub id: &'static str,
    pub name: &'static str,
    pub air_date_from: &'static str,
}

pub const CATEGORIES: &[Category] = &[
    Category {
        id: "top",
        name: "国漫高分榜",
        air_date_from: ">=2010-01-01",
    },
    Category {
        id: "recent",
        name: "近年国漫",
        air_date_from: ">=2023-01-01",
    },
    Category {
        id: "classic",
        name: "经典国漫",
        air_date_from: "<2010-01-01",
    },
];

pub fn category(id: &str) -> Option<&'static Category> {
    CATEGORIES.iter().find(|c| c.id == id)
}

pub fn search_body(cat: &Category) -> String {
    json!({
        "keyword": "",
        "sort": "score",
        "filter": {
            "type": [2],
            "tag": ["中国动画"],
            "air_date": [cat.air_date_from]
        }
    })
    .to_string()
}

#[derive(Deserialize)]
struct SearchResult {
    #[serde(default)]
    data: Vec<Subject>,
}

#[derive(Deserialize)]
struct Subject {
    id: u64,
    name: String,
    #[serde(default)]
    name_cn: String,
    date: Option<String>,
    platform: Option<String>,
    summary: Option<String>,
    rating: Option<Rating>,
    images: Option<Images>,
}

#[derive(Deserialize)]
struct Rating {
    score: Option<f32>,
    #[serde(default)]
    total: u64,
}

#[derive(Deserialize)]
struct Images {
    large: Option<String>,
    common: Option<String>,
}

pub fn page_size(body: &[u8]) -> usize {
    serde_json::from_slice::<SearchResult>(body)
        .map(|r| r.data.len())
        .unwrap_or(0)
}

pub fn items(bodies: &[Vec<u8>], min_votes: u64, limit: usize) -> serde_json::Result<Vec<Value>> {
    let mut subjects = Vec::new();
    for body in bodies {
        let result: SearchResult = serde_json::from_slice(body)?;
        subjects.extend(result.data);
    }
    let mut seen = HashSet::new();
    let mut rows: Vec<(f32, Value)> = subjects
        .into_iter()
        .filter_map(|s| {
            let rating = s.rating?;
            let score = rating.score.filter(|n| *n > 0.0 && *n <= 10.0)?;
            if rating.total < min_votes {
                return None;
            }
            let title = if s.name_cn.trim().is_empty() {
                s.name.trim()
            } else {
                s.name_cn.trim()
            };
            if s.id == 0 || title.is_empty() || !seen.insert(s.id) {
                return None;
            }
            let date = s
                .date
                .as_deref()
                .filter(|d| !d.is_empty() && *d != "0000-00-00");
            let year = date
                .and_then(|d| d.get(..4)?.parse::<u16>().ok())
                .filter(|n| (1900..=2100).contains(n));
            let mut overview = String::new();
            if let Some(platform) = s.platform.as_deref().filter(|p| !p.is_empty()) {
                overview.push_str(platform);
            }
            if let Some(date) = date {
                if !overview.is_empty() {
                    overview.push_str(" · ");
                }
                overview.push_str(&format!("首播 {date}"));
            }
            if let Some(summary) = s
                .summary
                .as_deref()
                .map(str::trim)
                .filter(|t| !t.is_empty())
            {
                if !overview.is_empty() {
                    overview.push_str(" · ");
                }
                overview.push_str(summary);
            }
            Some((
                score,
                json!({
                    "title": title,
                    "original_title": s.name,
                    "media_kind": "anime",
                    "release_year": year,
                    "vote_average": score,
                    "bangumi_id": s.id,
                    "poster_url": s.images.and_then(|i| i.large.or(i.common)),
                    "external_url": format!("https://bgm.tv/subject/{}", s.id),
                    "overview": overview,
                }),
            ))
        })
        .collect();
    rows.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    Ok(rows.into_iter().take(limit).map(|(_, v)| v).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_votes_and_sorts_by_score() {
        let fixture = r#"{"data":[
            {"id":1,"name":"A","name_cn":"甲","date":"2020-01-01","platform":"WEB",
             "rating":{"score":7.0,"total":500}},
            {"id":2,"name":"B","name_cn":"乙","date":"2021-01-01","platform":"WEB",
             "rating":{"score":9.0,"total":10}},
            {"id":3,"name":"C","name_cn":"","date":"2019-01-01","platform":"剧场版",
             "rating":{"score":8.0,"total":900}}
        ]}"#
        .as_bytes()
        .to_vec();
        let rows = items(&[fixture], 200, 40).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["title"], "C");
        assert_eq!(rows[1]["title"], "甲");
        assert_eq!(rows[0]["release_year"], 2019);
    }

    #[test]
    fn merges_pages_and_dedupes() {
        // 第一页高分但评分人数不够被过滤，第二页补齐；跨页重复只留一条。
        let page1 = r#"{"data":[
            {"id":1,"name":"A","name_cn":"甲","rating":{"score":9.5,"total":10}}
        ]}"#
        .as_bytes()
        .to_vec();
        let page2 = r#"{"data":[
            {"id":2,"name":"B","name_cn":"乙","rating":{"score":8.5,"total":900}},
            {"id":2,"name":"B","name_cn":"乙","rating":{"score":8.5,"total":900}},
            {"id":3,"name":"C","name_cn":"丙","rating":{"score":8.0,"total":500}}
        ]}"#
        .as_bytes()
        .to_vec();
        assert_eq!(page_size(&page1), 1);
        let rows = items(&[page1, page2], 200, 40).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["title"], "乙");
        assert_eq!(rows[1]["title"], "丙");
    }

    #[test]
    fn categories_resolve() {
        assert!(category("top").is_some());
        assert!(category("nope").is_none());
        assert!(search_body(category("top").unwrap()).contains("中国动画"));
    }
}
