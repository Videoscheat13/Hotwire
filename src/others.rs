//! Other runners: any build Portwatch VI lists as being tested, installed from its GitHub
//! releases. Hotwire knows nothing about them beyond their release files: it downloads the
//! Windows zip or exe, checks its SHA-256 against GitHub, unpacks it into its own folder and
//! starts the exe the player uses. Installers and Linux-only builds get their download page.

use crate::core::{self as c, Asset, Release, RepoError, Res};
use crate::portwatch::{self as pw, Listed};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

const RADAR: &str = "https://portradar.net/api/builds";

/// PortRadar's Windows builds on GitHub. Its builds hosted anywhere else are left out.
pub fn fetch_radar() -> Res<Vec<Listed>> {
    parse_radar(&c::http_get_text(RADAR)?)
}

pub fn parse_radar(text: &str) -> Res<Vec<Listed>> {
    let v: serde_json::Value = serde_json::from_str(text).map_err(|e| format!("PortRadar's list: {e}"))?;
    let mut out: Vec<Listed> = Vec::new();
    for b in v.get("builds").and_then(|b| b.as_array()).ok_or("PortRadar's list has no builds")? {
        let s = |k: &str| b.get(k).and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
        let flag = |k: &str| b.get(k).and_then(|x| x.as_bool()).unwrap_or(false);
        if s("platform") != "windows" {
            continue;
        }
        let url = s("url");
        let Some(path) = url.strip_prefix("https://github.com/").or_else(|| url.strip_prefix("http://github.com/")) else { continue };
        let mut parts = path.split(['/', '?', '#']).filter(|p| !p.is_empty());
        let (Some(owner), Some(name)) = (parts.next(), parts.next()) else { continue };
        let repo = format!("{owner}/{}", name.trim_end_matches(".git"));
        if !pw::is_github_repo(&repo) || out.iter().any(|l| l.repo.eq_ignore_ascii_case(&repo)) {
            continue;
        }
        let gpus: Vec<&str> = [("nvidia", "NVIDIA"), ("amd", "AMD"), ("intel", "Intel")].iter().filter(|(k, _)| flag(k)).map(|(_, n)| *n).collect();
        let name = if s("name").is_empty() { repo.clone() } else { s("name") };
        out.push(Listed { key: format!("gh:{}", repo.to_ascii_lowercase()), name, repo, gpus: gpus.join(" · "), on_portwatch: false, on_radar: true });
    }
    Ok(out)
}

/// Portwatch's list and PortRadar's together, one entry per GitHub repository, by name.
pub fn merge(portwatch: &[Listed], radar: &[Listed]) -> Vec<Listed> {
    let mut out: Vec<Listed> = portwatch.to_vec();
    for r in radar {
        match out.iter_mut().find(|l| l.repo.eq_ignore_ascii_case(&r.repo)) {
            Some(l) => {
                l.on_radar = true;
                l.gpus = r.gpus.clone();
            }
            None => out.push(r.clone()),
        }
    }
    out.sort_by_key(|l| l.name.to_ascii_lowercase());
    out
}

/// What Hotwire keeps about one installed Other runner.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Installed {
    pub name: String,
    pub repo: String,
    pub tag: String,
    pub dir: PathBuf,
    /// The exe Play starts, relative to `dir`.
    pub exe: Option<PathBuf>,
    /// Which releases it follows.
    #[serde(default)]
    pub want: Want,
}

/// Which releases an installed Other runner follows.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Want {
    /// Test builds (GitHub pre-releases) too.
    #[serde(default)]
    pub test: bool,
    /// Stay on this version: the player picked it.
    #[serde(default)]
    pub pin: Option<String>,
}

/// Portwatch key -> installed runner.
pub type State = BTreeMap<String, Installed>;

fn state_file() -> PathBuf {
    c::app_dir().join("others.json")
}

pub fn load() -> State {
    fs::read_to_string(state_file()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

pub fn save(s: &State) {
    let f = state_file();
    if let Some(d) = f.parent() {
        let _ = fs::create_dir_all(d);
    }
    if let Ok(t) = serde_json::to_string_pretty(s) {
        let _ = fs::write(f, t);
    }
}

/// Where a runner goes: "<Runners folder>\<name>", beside Hotwire's own runners. A name one of
/// those already uses gets " (other)" added.
pub fn folder_for(name: &str) -> PathBuf {
    let safe: String = name.chars().map(|ch| if ch.is_ascii_alphanumeric() || "-_. ".contains(ch) { ch } else { '_' }).collect();
    let mut safe = safe.trim().trim_matches('.').to_string();
    if safe.is_empty() {
        safe = "runner".into();
    }
    if c::LAYERS.iter().any(|l| l.folder().eq_ignore_ascii_case(&safe)) {
        safe.push_str(" (other)");
    }
    c::runners_dir().join(safe)
}

#[derive(Clone, Debug, PartialEq)]
pub enum Pack {
    /// A zip to unpack.
    Zip,
    /// One exe that is the runner itself.
    Exe,
}

/// What a release offers for Windows.
#[derive(Clone, Debug)]
pub enum Offer {
    /// Hotwire can install this file.
    Install { tag: String, asset: Asset, pack: Pack, sha256: Option<String> },
    /// Only an installer (Setup.exe) or other builds: the player gets the release page.
    Page { tag: String, why: String },
}

fn lower(s: &str) -> String {
    s.to_ascii_lowercase()
}

fn not_windows(n: &str) -> bool {
    ["linux", "macos", "darwin", "-mac", "_mac", "appimage", "source", "-src", "_src", ".sig", "sha256", "sha512", "checksum"].iter().any(|k| n.contains(k))
}

fn is_installer(n: &str) -> bool {
    ["setup", "installer", "install.exe", ".msi"].iter().any(|k| n.contains(k))
}

/// The Windows file Hotwire can install from a release, best first; `nvidia` prefers NVIDIA builds.
pub fn pick_asset(r: &Release, nvidia: bool) -> Option<(Asset, Pack)> {
    let mut best: Option<(i32, Asset, Pack)> = None;
    for a in &r.assets {
        let n = lower(&a.name);
        if not_windows(&n) || is_installer(&n) {
            continue;
        }
        let pack = if n.ends_with(".zip") {
            Pack::Zip
        } else if n.ends_with(".exe") {
            Pack::Exe
        } else {
            continue;
        };
        let mut score = if pack == Pack::Zip { 10 } else { 5 };
        for k in ["win", "x64", "portable"] {
            if n.contains(k) {
                score += 3;
            }
        }
        let (mine, other) = if nvidia { ("nvidia", "amd") } else { ("amd", "nvidia") };
        if n.contains(mine) {
            score += 4;
        }
        if n.contains(other) {
            score -= 4;
        }
        if best.as_ref().is_none_or(|(s, _, _)| score > *s) {
            best = Some((score, a.clone(), pack));
        }
    }
    best.map(|(_, a, p)| (a, p))
}

/// The SHA-256 GitHub keeps for the file, else the one in the release's notes.
fn sha_of(r: &Release, a: &Asset) -> Option<String> {
    c::expected_hash(&c::Found { release: r.clone(), asset: a.clone() })
}

fn installable(r: &Release, nvidia: bool) -> Option<Offer> {
    let (asset, pack) = pick_asset(r, nvidia)?;
    let sha256 = sha_of(r, &asset);
    Some(Offer::Install { tag: r.tag_name.clone(), asset, pack, sha256 })
}

/// What a runner offers, newest release first in `releases`. `want`: stable releases before
/// test ones, test ones too, or one version. `have`: the installed version, which is offered
/// again rather than an older one (a test build stays until a newer stable release comes).
pub fn offer(releases: &[Release], nvidia: bool, want: &Want, have: Option<&str>) -> Option<Offer> {
    let list: Vec<(&Release, Offer)> = releases.iter().filter_map(|r| installable(r, nvidia).map(|o| (r, o))).collect();
    if let Some(pin) = &want.pin {
        let found = list.iter().find(|(r, _)| r.tag_name == *pin).map(|(_, o)| o.clone());
        return Some(found.unwrap_or_else(|| Offer::Page { tag: pin.clone(), why: "This version is no longer on GitHub.".into() }));
    }
    let pick = if want.test { 0 } else { list.iter().position(|(r, _)| !r.prerelease).unwrap_or(0) };
    let mine = list.iter().position(|(r, _)| Some(r.tag_name.as_str()) == have);
    if let Some((_, o)) = list.get(mine.map_or(pick, |m| m.min(pick))) {
        return Some(o.clone());
    }
    let r = releases.first()?;
    let names: Vec<String> = r.assets.iter().map(|a| lower(&a.name)).collect();
    let why = if names.iter().any(|n| is_installer(n)) {
        "It comes as an installer, which Hotwire doesn't run for you."
    } else if names.is_empty() {
        "Its newest release has no files."
    } else {
        "Its newest release has no Windows zip or exe."
    };
    Some(Offer::Page { tag: r.tag_name.clone(), why: why.into() })
}

/// Looks up what a repository offers. `Ok(None)`: it has no releases at all.
/// `i`: the runner as it is installed, if it is.
pub fn look_up(repo: &str, nvidia: bool, i: Option<&Installed>) -> Res<Option<Offer>> {
    let want = i.map(|i| i.want.clone()).unwrap_or_default();
    releases(repo).map(|rel| offer(&rel, nvidia, &want, i.map(|i| i.tag.as_str())))
}

/// One release in the Versions window.
#[derive(Clone, Debug)]
pub struct Version {
    pub tag: String,
    pub test: bool,
    /// "2026-12-22", or empty.
    pub date: String,
    /// None: nothing in it that Hotwire can install.
    pub offer: Option<Offer>,
}

pub fn versions(repo: &str, nvidia: bool) -> Res<Vec<Version>> {
    Ok(releases(repo)?
        .iter()
        .map(|r| Version {
            tag: r.tag_name.clone(),
            test: r.prerelease,
            date: r.published_at.as_deref().unwrap_or("").chars().take(10).collect(),
            offer: installable(r, nvidia),
        })
        .collect())
}

pub fn releases(repo: &str) -> Res<Vec<Release>> {
    match c::fetch_repo_releases(repo) {
        Ok(rel) => Ok(rel),
        Err(RepoError::Gone) => Err(format!("github.com/{repo} has been taken down or removed.")),
        Err(RepoError::Other(e)) => Err(e),
    }
}

/// Exes in `dir` (two levels down) a player might start, by path relative to `dir`.
pub fn exes(dir: &Path) -> Vec<PathBuf> {
    fn walk(base: &Path, d: &Path, depth: u32, out: &mut Vec<PathBuf>) {
        let Ok(rd) = fs::read_dir(d) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                if depth < 2 {
                    walk(base, &p, depth + 1, out);
                }
            } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("exe")) {
                let n = lower(&p.file_name().unwrap_or_default().to_string_lossy());
                if ["unins", "uninstall", "crash", "vc_redist", "vcredist", "dxsetup", "updater", "setup"].iter().any(|k| n.contains(k)) {
                    continue;
                }
                if let Ok(rel) = p.strip_prefix(base) {
                    out.push(rel.to_path_buf());
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, 0, &mut out);
    out.sort_by_key(|p| (p.components().count(), lower(&p.to_string_lossy())));
    out
}

/// The program to start when there's a clear one: one named "launcher", the only exe, the only
/// exe at the top of the folder, or a top-level Play.cmd.
pub fn guess_exe(dir: &Path) -> Option<PathBuf> {
    let all = exes(dir);
    if let Some(p) = all.iter().find(|p| lower(&p.to_string_lossy()).contains("launcher")) {
        return Some(p.clone());
    }
    if all.len() == 1 {
        return all.into_iter().next();
    }
    let top: Vec<&PathBuf> = all.iter().filter(|p| p.components().count() == 1).collect();
    if top.len() == 1 {
        return Some(top[0].clone());
    }
    ["Play.cmd", "play.cmd", "PLAY.cmd"].iter().map(PathBuf::from).find(|p| dir.join(p).is_file())
}

/// Downloads, checks and unpacks a runner into `dir`; returns the files written.
/// Files already in `dir` that the new version doesn't have (settings, saves) are kept.
pub fn install(offer: &Offer, dir: &Path, progress: impl FnMut(u64, u64)) -> Res<usize> {
    let Offer::Install { asset, pack, sha256, .. } = offer else {
        return Err("nothing to install".into());
    };
    let Some(want) = sha256 else {
        return Err("GitHub has no SHA-256 for this file, so Hotwire can't check it. Use its download page instead.".into());
    };
    let work = c::download_dir().join("other");
    let _ = fs::remove_dir_all(&work);
    fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let file_name = Path::new(&asset.name).file_name().ok_or("bad file name")?.to_owned();
    let file = work.join(&file_name);
    c::download(&asset.browser_download_url, &file, asset.size, progress)?;
    let got = c::sha256_file(&file)?;
    if !got.eq_ignore_ascii_case(want) {
        let _ = fs::remove_dir_all(&work);
        return Err(format!("The download doesn't match GitHub's SHA-256 ({got} instead of {want}). Nothing was installed."));
    }
    let ex = work.join("x");
    fs::create_dir_all(&ex).map_err(|e| e.to_string())?;
    match pack {
        Pack::Zip => {
            let f = fs::File::open(&file).map_err(|e| e.to_string())?;
            zip::ZipArchive::new(f).map_err(|e| e.to_string())?.extract(&ex).map_err(|e| format!("couldn't unpack the zip: {e}"))?;
        }
        Pack::Exe => {
            fs::copy(&file, ex.join(&file_name)).map_err(|e| e.to_string())?;
        }
    }
    // A zip with one folder inside: its contents are the runner.
    let mut src = ex.clone();
    loop {
        let items: Vec<_> = fs::read_dir(&src).map_err(|e| e.to_string())?.flatten().collect();
        if items.len() == 1 && items[0].path().is_dir() {
            src = items[0].path();
        } else {
            break;
        }
    }
    let n = copy_over(&src, dir)?;
    let _ = fs::remove_dir_all(&work);
    Ok(n)
}

fn copy_over(from: &Path, to: &Path) -> Res<usize> {
    fs::create_dir_all(to).map_err(|e| e.to_string())?;
    let mut n = 0;
    for e in fs::read_dir(from).map_err(|e| e.to_string())?.flatten() {
        let p = e.path();
        let dest = to.join(e.file_name());
        if p.is_dir() {
            n += copy_over(&p, &dest)?;
        } else {
            fs::copy(&p, &dest).map_err(|e| format!("couldn't write {}: {e} (is the runner still open?)", dest.display()))?;
            n += 1;
        }
    }
    Ok(n)
}

/// The runner's exe is open (Windows won't let it be written while it runs), so it can't be updated now.
pub fn in_use(i: &Installed) -> bool {
    let Some(rel) = &i.exe else { return false };
    let exe = i.dir.join(rel);
    exe.is_file() && fs::OpenOptions::new().write(true).open(&exe).is_err()
}

/// Which listed runners are new since the lists were last seen. `seen`: the saved list, None
/// the first time (then nothing counts as new). Returns (new keys, the list to save).
pub fn new_since(seen: Option<&str>, keys: &[String]) -> (std::collections::BTreeSet<String>, String) {
    let old: std::collections::BTreeSet<String> = seen.map(|t| t.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect()).unwrap_or_default();
    let new = if seen.is_some() { keys.iter().filter(|k| !old.contains(*k)).cloned().collect() } else { Default::default() };
    let mut all = old;
    all.extend(keys.iter().cloned());
    (new, all.into_iter().collect::<Vec<_>>().join("\n"))
}

/// Remembers the listed runners in seen.txt and returns the ones that weren't there before.
pub fn take_new(keys: &[String]) -> std::collections::BTreeSet<String> {
    let path = c::app_dir().join("seen.txt");
    let (new, save) = new_since(fs::read_to_string(&path).ok().as_deref(), keys);
    let _ = fs::create_dir_all(c::app_dir());
    let _ = fs::write(&path, save);
    new
}

/// Starts the runner's exe in its own folder.
pub fn start(i: &Installed) -> Res<std::process::Child> {
    let rel = i.exe.as_ref().ok_or("Choose which exe to start first.")?;
    let exe = i.dir.join(rel);
    if !exe.is_file() {
        return Err(format!("{} is missing. Install it again, or choose another exe.", exe.display()));
    }
    let script = exe.extension().is_some_and(|x| x.eq_ignore_ascii_case("cmd") || x.eq_ignore_ascii_case("bat"));
    let mut cmd = if script {
        let mut c = std::process::Command::new("cmd");
        c.arg("/c").arg(&exe);
        c
    } else {
        std::process::Command::new(&exe)
    };
    cmd.current_dir(exe.parent().unwrap_or(&i.dir))
        .spawn()
        .map_err(|e| format!("couldn't start {}: {e}", exe.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset(n: &str) -> Asset {
        Asset { name: n.into(), browser_download_url: String::new(), size: 1, digest: Some(format!("sha256:{}", "a".repeat(64))) }
    }
    fn rel(tag: &str, pre: bool, names: &[&str]) -> Release {
        Release { tag_name: tag.into(), body: None, draft: false, prerelease: pre, published_at: None, assets: names.iter().map(|n| asset(n)).collect() }
    }

    #[test]
    fn picks_the_windows_file() {
        let r = rel("v1", false, &["x-linux-x86_64.tar.gz", "SHA256SUMS.txt", "x-Setup.exe", "x-win64.zip", "x-source.zip"]);
        assert_eq!(pick_asset(&r, true).unwrap().0.name, "x-win64.zip");
        let r = rel("v1", false, &["TEQUILA-portable-windows-amd.zip", "TEQUILA-Setup.exe"]);
        assert_eq!(pick_asset(&r, false).unwrap().0.name, "TEQUILA-portable-windows-amd.zip");
        let r = rel("v1", false, &["ctavi.exe"]);
        assert_eq!(pick_asset(&r, true).unwrap().1, Pack::Exe);
        assert!(pick_asset(&rel("v1", false, &["Setup-VI.exe", "Setup-VI.exe.sha256.txt"]), true).is_none());
    }

    #[test]
    fn offers_stable_first_then_the_page() {
        let list = [rel("v2-test", true, &["a-win64.zip"]), rel("v1", false, &["a-win64.zip"])];
        match offer(&list, true, &Want::default(), None) {
            Some(Offer::Install { tag, sha256, .. }) => {
                assert_eq!(tag, "v1");
                assert_eq!(sha256.unwrap().len(), 64);
            }
            o => panic!("{o:?}"),
        }
        match offer(&[rel("v3", false, &["sixmoon-setup.exe"])], true, &Want::default(), None) {
            Some(Offer::Page { why, .. }) => assert!(why.contains("installer")),
            o => panic!("{o:?}"),
        }
        assert!(offer(&[], true, &Want::default(), None).is_none());
    }

    #[test]
    fn follows_what_the_player_wants() {
        let list = [rel("v3-test", true, &["a.zip"]), rel("v2", false, &["a.zip"]), rel("v2-test", true, &["a.zip"]), rel("v1", false, &["a.zip"])];
        let tag = |want: Want, have: Option<&str>| match offer(&list, true, &want, have) {
            Some(Offer::Install { tag, .. }) => tag,
            o => panic!("{o:?}"),
        };
        let test = || Want { test: true, pin: None };
        assert_eq!(tag(test(), Some("v2")), "v3-test");
        assert_eq!(tag(Want::default(), Some("v1")), "v2");
        // Back on stable: a newer test build stays, an older one is updated.
        assert_eq!(tag(Want::default(), Some("v3-test")), "v3-test");
        assert_eq!(tag(Want::default(), Some("v2-test")), "v2");
        // A version the player picked stays, also when there are newer ones.
        assert_eq!(tag(Want { test: true, pin: Some("v1".into()) }, Some("v1")), "v1");
        assert!(matches!(offer(&list, true, &Want { test: false, pin: Some("v0".into()) }, Some("v0")), Some(Offer::Page { .. })));
        // others.json from Hotwire 1.3.0 has no "want".
        let old: Installed = serde_json::from_str(r#"{"name":"A","repo":"x/a","tag":"v1","dir":"D:/a","exe":null}"#).unwrap();
        assert_eq!(old.want, Want::default());
    }

    #[test]
    fn reads_portradar_and_merges() {
        let json = r#"{"site":{},"builds":[
            {"name":"A","url":"https://github.com/x/a","platform":"windows","nvidia":true,"amd":true,"intel":false},
            {"name":"B","url":"https://github.com/y/b/releases","platform":"windows","nvidia":false,"amd":true},
            {"name":"M","url":"https://git.example.st/z/m","platform":"windows","nvidia":true},
            {"name":"L","url":"https://github.com/z/l","platform":"linux","amd":true},
            {"name":"F","url":"https://fluxer.com/channels/1/2","platform":"windows"}]}"#;
        let r = parse_radar(json).unwrap();
        let repos: Vec<&str> = r.iter().map(|l| l.repo.as_str()).collect();
        assert_eq!(repos, ["x/a", "y/b"]);
        assert_eq!(r[0].gpus, "NVIDIA · AMD");
        let pw = vec![Listed { key: "a".into(), name: "A".into(), repo: "X/A".into(), gpus: String::new(), on_portwatch: true, on_radar: false }];
        let m = merge(&pw, &r);
        assert_eq!(m.len(), 2);
        assert_eq!(m[0].key, "a");
        assert!(m[0].on_portwatch && m[0].on_radar);
        assert_eq!(m[1].key, "gh:y/b");
    }

    #[test]
    fn finds_the_exe_to_start() {
        let d = std::env::temp_dir().join(format!("hotwire-others-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("bin")).unwrap();
        fs::write(d.join("bin/game.exe"), "x").unwrap();
        fs::write(d.join("unins000.exe"), "x").unwrap();
        assert_eq!(guess_exe(&d), Some(PathBuf::from("bin").join("game.exe")));
        fs::write(d.join("bin/other.exe"), "x").unwrap();
        fs::write(d.join("Play.cmd"), "x").unwrap();
        assert_eq!(guess_exe(&d), Some(PathBuf::from("Play.cmd")));
        fs::write(d.join("Bandaid.exe"), "x").unwrap();
        assert_eq!(guess_exe(&d), Some(PathBuf::from("Bandaid.exe")));
        fs::write(d.join("Runner Launcher.exe"), "x").unwrap();
        assert_eq!(guess_exe(&d), Some(PathBuf::from("Runner Launcher.exe")));
        assert!(folder_for("a/b:c").ends_with("a_b_c"));
        assert!(folder_for("vodka").ends_with("vodka (other)"));
        assert!(folder_for("bandaid").starts_with(c::runners_dir()));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn marks_new_runners() {
        let keys = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        // First time: nothing is new, everything is remembered.
        let (new, saved) = new_since(None, &keys(&["a", "b"]));
        assert!(new.is_empty());
        // Next time: only "c" is new; "a" left the lists but stays remembered.
        let (new, saved) = new_since(Some(&saved), &keys(&["b", "c"]));
        assert_eq!(new.into_iter().collect::<Vec<_>>(), vec!["c"]);
        assert_eq!(saved, "a\nb\nc");
    }
}
