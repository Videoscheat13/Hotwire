//! Port Status: how far each runner has got, from Portwatch VI's public data
//! (https://portwatch-vi.xyz, player test reports collected by its PortWatch Lab).

use crate::core::{self as c, Res};
use serde_json::Value;

pub const SITE: &str = "https://portwatch-vi.xyz/";
const DATA: [&str; 2] = ["https://portwatch-vi.xyz/data/community.json", "https://raw.githubusercontent.com/4lwayz/portwatch-vi/main/data/community.json"];
/// A build needs this many reports with a screenshot or video before it is ranked, as on the site.
const MIN_EVIDENCE: u64 = 10;

#[derive(Clone, Debug)]
pub struct Build {
    /// Portwatch's key, e.g. "vodka".
    pub key: String,
    pub name: String,
    pub repo: Option<String>,
    /// 0 to 100.
    pub score: f64,
    /// How far it gets, in words: "Playable", "In the world", ...
    pub reached: &'static str,
    pub fps: Option<f64>,
    pub render: Option<f64>,
    pub vram_gb: Option<f64>,
    pub testers: u64,
    /// "NVIDIA", "AMD", ... in the order of the reports.
    pub vendors: Vec<String>,
}

impl Build {
    pub fn report_url(&self) -> String {
        format!("{SITE}lab/#report/{}", self.key)
    }
}

/// Any build Portwatch lists as being tested, with its GitHub repository.
#[derive(Clone, Debug)]
pub struct Listed {
    pub key: String,
    pub name: String,
    pub repo: String,
    /// Graphics cards it is made for, e.g. "NVIDIA · AMD" (from PortRadar; empty if unknown).
    pub gpus: String,
    pub on_portwatch: bool,
    pub on_radar: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Report {
    /// Every build being tested that has a GitHub repository, ranked or not, by name.
    pub listed: Vec<Listed>,
    /// ISO time of the data, e.g. 2026-12-12T12:22:31.896Z.
    pub updated: String,
    /// The PC the scores are measured against.
    pub reference: String,
    pub testers: u64,
    pub reports: u64,
    /// Best first.
    pub ranked: Vec<Build>,
}

pub fn fetch() -> Res<Report> {
    let mut last = String::new();
    for url in DATA {
        match c::http_get_text(url) {
            Ok(text) => return parse(&text),
            Err(e) => last = e,
        }
    }
    Err(last)
}

fn reached(key: &str) -> &'static str {
    match key {
        "loads" => "Starts",
        "boots" => "First picture",
        "menu" => "Main menu",
        "world" => "In the world",
        "playable" => "Playable",
        "complete" => "Complete",
        _ => "Getting started",
    }
}

/// "owner/name" on GitHub; not "gitlab.com/x/y" or a radicle address.
pub fn is_github_repo(r: &str) -> bool {
    let parts: Vec<&str> = r.split('/').collect();
    parts.len() == 2 && !parts[0].contains('.') && !r.contains(':') && parts.iter().all(|p| !p.is_empty())
}

pub fn parse(text: &str) -> Res<Report> {
    let v: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let num = |v: &Value, k: &str| v.get(k).and_then(Value::as_f64);
    let mut ranked = Vec::new();
    let mut listed = Vec::new();
    if let Some(builds) = v.get("builds").and_then(Value::as_object) {
        for (key, b) in builds {
            if b.get("status").and_then(Value::as_str) != Some("testing") {
                continue;
            }
            // Only plain GitHub "owner/name" repositories (not GitLab or other hosts).
            if let Some(repo) = b.get("repo").and_then(Value::as_str).filter(|r| is_github_repo(r)) {
                listed.push(Listed { key: key.clone(), name: b.get("name").and_then(Value::as_str).unwrap_or(key).to_string(), repo: repo.to_string(), gpus: String::new(), on_portwatch: true, on_radar: false });
            }
            let lab = b.get("lab").cloned().unwrap_or(Value::Null);
            let Some(score) = num(&lab, "score") else { continue };
            let evidence = b.get("withEvidence").and_then(Value::as_u64).unwrap_or(0);
            if evidence < MIN_EVIDENCE {
                continue;
            }
            let gta = b.get("gta").cloned().unwrap_or(Value::Null);
            let tracks = lab.get("tracks").cloned().unwrap_or(Value::Null);
            let mut vendors: Vec<(String, u64)> = b
                .get("byVendor")
                .and_then(Value::as_object)
                .map(|m| m.iter().map(|(k, x)| (k.clone(), x.get("reports").and_then(Value::as_u64).unwrap_or(0))).collect())
                .unwrap_or_default();
            vendors.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
            ranked.push(Build {
                key: key.clone(),
                name: b.get("name").and_then(Value::as_str).unwrap_or(key).to_string(),
                repo: b.get("repo").and_then(Value::as_str).filter(|r| r.contains('/')).map(str::to_string),
                score,
                reached: reached(lab.get("reached").and_then(Value::as_str).unwrap_or("")),
                fps: num(&gta, "fps").filter(|f| *f > 0.0),
                render: num(&tracks, "render").filter(|r| *r > 0.0),
                vram_gb: num(&gta, "vramGb").filter(|g| *g > 0.0),
                testers: b.get("testers").and_then(Value::as_u64).unwrap_or(0),
                vendors: vendors.into_iter().map(|(k, _)| k).collect(),
            });
        }
    }
    ranked.sort_by(|a, b| b.score.total_cmp(&a.score).then(b.testers.cmp(&a.testers)));
    listed.sort_by_key(|l| l.name.to_ascii_lowercase());
    let totals = v.get("totals").cloned().unwrap_or(Value::Null);
    Ok(Report {
        listed,
        updated: v.get("updated").and_then(Value::as_str).unwrap_or("").to_string(),
        reference: v.get("reference").and_then(Value::as_str).unwrap_or("").to_string(),
        testers: totals.get("testers").and_then(Value::as_u64).unwrap_or(0),
        reports: totals.get("reports").and_then(Value::as_u64).unwrap_or(0),
        ranked,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranks_only_tested_builds_with_evidence() {
        let json = r#"{"updated":"2026-12-12T12:22:31Z","reference":"a test PC","totals":{"testers":5,"reports":9},
          "builds":{
            "a":{"name":"A","repo":"x/a","status":"testing","lab":{"score":80,"reached":"playable","tracks":{"render":0.5}},"gta":{"fps":30},"testers":10,"withEvidence":12,"byVendor":{"AMD":{"reports":1},"NVIDIA":{"reports":5}}},
            "b":{"name":"B","status":"testing","lab":{"score":95},"testers":3,"withEvidence":2},
            "c":{"name":"C","status":"retired","lab":{"score":99},"testers":3,"withEvidence":50},
            "d":{"name":"D","status":"testing","lab":{"score":90,"reached":"menu"},"testers":4,"withEvidence":10}
          }}"#;
        let r = parse(json).unwrap();
        assert_eq!(r.testers, 5);
        let names: Vec<&str> = r.ranked.iter().map(|b| b.name.as_str()).collect();
        assert_eq!(names, ["D", "A"]);
        let a = &r.ranked[1];
        assert_eq!(a.reached, "Playable");
        assert_eq!(a.vendors, ["NVIDIA", "AMD"]);
        assert_eq!(a.fps, Some(30.0));
        assert_eq!(a.repo.as_deref(), Some("x/a"));
        assert!(r.ranked[0].repo.is_none());
    }
}
