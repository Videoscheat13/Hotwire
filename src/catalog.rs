//! Hotwire's runner list, read from runners.json in Hotwire's own GitHub repository. With it a
//! runner's name, repository, description or graphics cards can change, a runner can be retired,
//! and runners can be added to or taken off the Other runners list, without a new Hotwire.
//! How a runner is installed and started stays in Hotwire itself. The list built into Hotwire is
//! the fallback; the last list fetched is kept in %LOCALAPPDATA%\Hotwire\runners.json, so it
//! also applies when GitHub can't be reached.

use crate::core::{self as c, Layer, LAYERS};
use crate::portwatch::Listed;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::RwLock;

pub const URL: &str = "https://raw.githubusercontent.com/Videoscheat13/Hotwire/main/runners.json";

/// What runners.json may change about one of Hotwire's own runners. Anything left out keeps
/// the value built into Hotwire.
#[derive(Deserialize, Default, Clone, Debug)]
#[serde(default)]
struct Own {
    name: Option<String>,
    repo: Option<String>,
    blurb: Option<String>,
    gpus: Option<Vec<String>>,
    /// Off the Not installed list and the Welcome page; a copy you have keeps working.
    retired: bool,
}

/// A runner added to the Other runners list.
#[derive(Deserialize, Clone, Debug)]
struct Extra {
    name: String,
    repo: String,
    #[serde(default)]
    gpus: Vec<String>,
}

#[derive(Deserialize, Default, Debug)]
#[serde(default)]
struct File {
    /// Hotwire's own runners, by key (larp, larp-amd, vodka, revictory, bogdy).
    runners: BTreeMap<String, Own>,
    add: Vec<Extra>,
    /// GitHub repositories taken off the Other runners list.
    remove: Vec<String>,
}

/// The list as it applies: strings are leaked once per change, so Layer's methods can go on
/// returning &'static str.
#[derive(Default)]
struct Applied {
    name: [Option<&'static str>; 5],
    repo: [Option<&'static str>; 5],
    blurb: [Option<&'static str>; 5],
    gpus: [Option<&'static [&'static str]>; 5],
    cards: [Option<&'static str>; 5],
    retired: [bool; 5],
    add: Vec<Listed>,
    remove: Vec<String>,
    text: String,
}

static LIST: RwLock<Option<Applied>> = RwLock::new(None);

fn idx(l: Layer) -> usize {
    LAYERS.iter().position(|x| *x == l).unwrap_or(0)
}

fn get<T: Copy>(f: impl Fn(&Applied) -> T) -> Option<T> {
    LIST.read().ok()?.as_ref().map(f)
}

pub fn name(l: Layer) -> Option<&'static str> {
    get(|a| a.name[idx(l)]).flatten()
}
pub fn repo(l: Layer) -> Option<&'static str> {
    get(|a| a.repo[idx(l)]).flatten()
}
pub fn blurb(l: Layer) -> Option<&'static str> {
    get(|a| a.blurb[idx(l)]).flatten()
}
pub fn gpus(l: Layer) -> Option<&'static [&'static str]> {
    get(|a| a.gpus[idx(l)]).flatten()
}
pub fn cards(l: Layer) -> Option<&'static str> {
    get(|a| a.cards[idx(l)]).flatten()
}
/// Taken off the lists of runners to install.
pub fn retired(l: Layer) -> bool {
    get(|a| a.retired[idx(l)]).unwrap_or(false)
}

/// Owner/name with only the characters GitHub allows.
fn good_repo(r: &str) -> bool {
    let parts: Vec<&str> = r.split('/').collect();
    parts.len() == 2 && parts.iter().all(|p| !p.is_empty() && p.len() <= 100 && p.chars().all(|ch| ch.is_ascii_alphanumeric() || "-_.".contains(ch)) && !p.starts_with('.'))
}

fn text_ok(s: &str, max: usize) -> bool {
    let s = s.trim();
    !s.is_empty() && s.chars().count() <= max && !s.chars().any(char::is_control)
}

fn leak(s: &str) -> &'static str {
    Box::leak(s.trim().to_string().into_boxed_str())
}

/// Reads runners.json. Values that don't look right are skipped one by one, so one mistake
/// doesn't throw away the rest.
fn parse(text: &str) -> Result<Applied, String> {
    let f: File = serde_json::from_str(text).map_err(|e| format!("Hotwire's runner list: {e}"))?;
    let mut a = Applied { text: text.to_string(), ..Default::default() };
    for (k, o) in &f.runners {
        let Some(i) = LAYERS.iter().position(|l| l.key() == k.trim()) else { continue };
        a.name[i] = o.name.as_deref().filter(|s| text_ok(s, 40)).map(leak);
        a.repo[i] = o.repo.as_deref().map(str::trim).filter(|r| good_repo(r)).map(leak);
        a.blurb[i] = o.blurb.as_deref().filter(|s| text_ok(s, 200)).map(leak);
        if let Some(g) = &o.gpus {
            let g: Vec<&'static str> = g.iter().filter(|s| text_ok(s, 30)).take(4).map(|s| leak(s)).collect();
            if !g.is_empty() {
                a.cards[i] = Some(leak(&g.join(" · ")));
                a.gpus[i] = Some(Box::leak(g.into_boxed_slice()));
            }
        }
        a.retired[i] = o.retired;
    }
    for e in &f.add {
        let repo = e.repo.trim();
        if !good_repo(repo) || !text_ok(&e.name, 40) || a.add.iter().any(|l| l.repo.eq_ignore_ascii_case(repo)) {
            continue;
        }
        let gpus: Vec<&str> = e.gpus.iter().map(|s| s.trim()).filter(|s| text_ok(s, 30)).take(4).collect();
        a.add.push(Listed { key: format!("gh:{}", repo.to_ascii_lowercase()), name: e.name.trim().to_string(), repo: repo.to_string(), gpus: gpus.join(" · "), on_portwatch: false, on_radar: false });
    }
    a.remove = f.remove.iter().map(|r| r.trim().to_ascii_lowercase()).filter(|r| good_repo(r)).collect();
    Ok(a)
}

fn cache_file() -> PathBuf {
    c::app_dir().join("runners.json")
}

/// Puts a list in place. A runner whose repository it changes is asked about again, so a
/// "taken down" from its old repository doesn't stick.
fn apply(a: Applied) {
    let moved: Vec<Layer> = LAYERS.into_iter().filter(|l| a.repo[idx(*l)].is_some_and(|r| !r.eq_ignore_ascii_case(l.builtin_repo()))).collect();
    if let Ok(mut g) = LIST.write() {
        *g = Some(a);
    }
    for l in moved {
        c::forget_gone(l);
    }
}

/// At start: the list fetched last time, if any.
pub fn load_cached() {
    if let Some(a) = fs::read_to_string(cache_file()).ok().and_then(|t| parse(&t).ok()) {
        apply(a);
    }
}

/// Fetches the list from GitHub and keeps it. Returns whether anything changed. When GitHub
/// can't be reached, or the list doesn't read, the one in use stays.
pub fn refresh() -> Result<bool, String> {
    let text = c::http_get_text(URL)?;
    let a = parse(&text)?;
    if get(|x| x.text == text) == Some(true) {
        return Ok(false);
    }
    let _ = fs::create_dir_all(c::app_dir());
    let _ = fs::write(cache_file(), &text);
    apply(a);
    Ok(true)
}

/// The Other runners list with the list's changes: removed repositories left out, added
/// runners put in (unless they are on it already).
pub fn adjust(mut list: Vec<Listed>) -> Vec<Listed> {
    let Ok(g) = LIST.read() else { return list };
    let Some(a) = g.as_ref() else { return list };
    list.retain(|l| !a.remove.contains(&l.repo.to_ascii_lowercase()));
    for e in &a.add {
        if !list.iter().any(|l| l.repo.eq_ignore_ascii_case(&e.repo)) && !a.remove.contains(&e.repo.to_ascii_lowercase()) {
            list.push(e.clone());
        }
    }
    list.sort_by_key(|l| l.name.to_ascii_lowercase());
    list
}

/// Put on the Other runners list by Hotwire's runner list.
pub fn is_added(key: &str) -> bool {
    get(|a| a.add.iter().any(|l| l.key == key)).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_list_and_skips_bad_values() {
        let a = parse(
            r#"{
              "runners": {
                "vodka": {"name": "VODKA 2", "repo": "skuza-oss/vodka-next", "gpus": ["NVIDIA RTX", "AMD"]},
                "larp": {"retired": true, "repo": "https://evil.example/x", "name": ""},
                "nope": {"name": "Unknown"}
              },
              "add": [
                {"name": "Kestrel", "repo": "someone/kestrel", "gpus": ["NVIDIA"]},
                {"name": "Bad", "repo": "../../etc"},
                {"name": "Twice", "repo": "SOMEONE/Kestrel"}
              ],
              "remove": ["Fake/Runner", "not a repo"],
              "future": 1
            }"#,
        )
        .unwrap();
        let v = idx(Layer::Vodka);
        assert_eq!(a.name[v], Some("VODKA 2"));
        assert_eq!(a.repo[v], Some("skuza-oss/vodka-next"));
        assert_eq!(a.cards[v], Some("NVIDIA RTX · AMD"));
        assert_eq!(a.blurb[v], None);
        let l = idx(Layer::Larp);
        assert!(a.retired[l]);
        assert_eq!(a.repo[l], None);
        assert_eq!(a.name[l], None);
        assert_eq!(a.add.len(), 1);
        assert_eq!(a.add[0].key, "gh:someone/kestrel");
        assert_eq!(a.remove, vec!["fake/runner".to_string()]);
        assert!(parse("not json").is_err());
    }

    #[test]
    fn adjusts_the_other_runners_list() {
        let li = |n: &str, r: &str| Listed { key: format!("gh:{}", r.to_ascii_lowercase()), name: n.into(), repo: r.into(), gpus: String::new(), on_portwatch: true, on_radar: false };
        let a = parse(r#"{"add": [{"name": "Zeta", "repo": "z/zeta"}, {"name": "Already", "repo": "a/one"}], "remove": ["b/two"]}"#).unwrap();
        *LIST.write().unwrap() = Some(a);
        let out = adjust(vec![li("One", "a/one"), li("Two", "B/Two")]);
        *LIST.write().unwrap() = None;
        let names: Vec<&str> = out.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["One", "Zeta"]);
    }
}
