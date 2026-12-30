//! Everything that isn't UI: settings, GitHub releases, download + install with backup,
//! the game folder, options.ini and starting the game.

use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const GAME_EXE: &str = "game_scarlett_master.exe";
const UA: &str = "hotwire-larp-launcher";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Belong to the player: never overwritten by an update.
const KEEP_DIRS: [&str; 5] = ["cache", "data", "logs", "mods", "mfg"];
const KEEP_FILES: [&str; 4] = ["game-dir.txt", "options.ini", "controls.ini", "settings.ini"];

pub type Res<T> = Result<T, String>;
fn err<E: ToString>(e: E) -> String {
    e.to_string()
}

// ------------------------------------------------------------------ runners

/// A runner Hotwire installs, updates and starts. LARP and the runners built on it (Larp-AMD,
/// VODKA) are started by Hotwire itself with the player's settings; ReVIctory and VIctory Bogdy
/// come with their own launcher or start script, which Hotwire opens.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Layer {
    Larp,
    LarpAmd,
    Vodka,
    ReVictory,
    Bogdy,
}

/// How a runner is started, and which of Hotwire's tools fit it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// bin\larp.exe with bin\launch.ps1: LARP and Larp-AMD.
    Larp,
    /// vodka.exe with its runtimes.
    Vodka,
    /// Has its own launcher or start script: Hotwire installs, updates and opens it.
    Own,
}

pub const LAYERS: [Layer; 5] = [Layer::Larp, Layer::LarpAmd, Layer::Vodka, Layer::ReVictory, Layer::Bogdy];

static LAYER: AtomicU8 = AtomicU8::new(0);

/// The runner chosen in Hotwire. Switching is only allowed while nothing is running.
pub fn layer() -> Layer {
    LAYERS.get(LAYER.load(Ordering::Relaxed) as usize).copied().unwrap_or(Layer::Larp)
}

// Runners whose GitHub repository answered 404 (removed or made private), one bit each, and the
// ones that answered at all, so "not checked yet" stays apart from "there".
static GONE: AtomicU8 = AtomicU8::new(0);
static SEEN: AtomicU8 = AtomicU8::new(0);

fn bit(l: Layer) -> u8 {
    1 << LAYERS.iter().position(|x| *x == l).unwrap_or(0)
}

/// Runners last seen taken down, so Hotwire still knows when GitHub can't be asked.
fn gone_file() -> PathBuf {
    app_dir().join("gone.txt")
}

pub fn load_gone() {
    if let Ok(t) = fs::read_to_string(gone_file()) {
        for k in t.lines() {
            if let Some(l) = LAYERS.iter().find(|l| l.key() == k.trim()) {
                GONE.fetch_or(bit(*l), Ordering::Relaxed);
                SEEN.fetch_or(bit(*l), Ordering::Relaxed);
            }
        }
    }
}

#[cfg(not(test))]
fn save_gone() {
    let list: Vec<&str> = LAYERS.iter().filter(|l| is_gone(**l)).map(|l| l.key()).collect();
    let _ = fs::create_dir_all(app_dir());
    let _ = fs::write(gone_file(), list.join("\n"));
}

#[cfg(test)]
fn save_gone() {}

fn mark_gone(l: Layer, gone: bool) {
    let was = GONE.load(Ordering::Relaxed);
    mark_gone_bits(l, gone);
    if GONE.load(Ordering::Relaxed) != was {
        save_gone();
    }
}

fn mark_gone_bits(l: Layer, gone: bool) {
    SEEN.fetch_or(bit(l), Ordering::Relaxed);
    if gone {
        GONE.fetch_or(bit(l), Ordering::Relaxed);
    } else {
        GONE.fetch_and(!bit(l), Ordering::Relaxed);
    }
}

/// Its repository changed: ask GitHub about it again.
pub fn forget_gone(l: Layer) {
    GONE.fetch_and(!bit(l), Ordering::Relaxed);
    SEEN.fetch_and(!bit(l), Ordering::Relaxed);
}

/// GitHub said this runner's repository doesn't exist (any more).
pub fn is_gone(l: Layer) -> bool {
    GONE.load(Ordering::Relaxed) & bit(l) != 0
}

/// Hotwire has asked GitHub about this runner in this session.
pub fn is_checked(l: Layer) -> bool {
    SEEN.load(Ordering::Relaxed) & bit(l) != 0
}

/// Why a runner that is gone can't be installed or updated.
pub fn gone_text(l: Layer) -> String {
    format!("{}'s GitHub page has been taken down (github.com/{}).", l.name(), l.repo())
}

fn releases_cache(l: Layer) -> PathBuf {
    app_dir().join("releases").join(format!("{}.json", l.key()))
}

fn parse_releases(text: &str) -> Res<Vec<Release>> {
    let mut list: Vec<Release> = serde_json::from_str(text).map_err(err)?;
    list.retain(|r| !r.draft);
    // ISO-8601 dates sort as text.
    list.sort_by(|a, b| b.published_at.cmp(&a.published_at));
    Ok(list)
}

/// The release list Hotwire last got from GitHub for this runner: its notes and versions stay
/// readable when GitHub can't be reached or the repository is gone.
pub fn cached_releases(l: Layer) -> Option<Vec<Release>> {
    parse_releases(&fs::read_to_string(releases_cache(l)).ok()?).ok().filter(|v| !v.is_empty())
}

/// The lines of the build note a runner's package carries (BUILD.txt: version, branch, commit,
/// shader cache impact), for when its release notes can't be had.
pub fn build_note(root: &Path) -> Vec<String> {
    fs::read_to_string(root.join("BUILD.txt"))
        .unwrap_or_default()
        .replace('\r', "")
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .take(12)
        .map(String::from)
        .collect()
}

/// Asks GitHub whether the runner's repository is there; marks it gone on a 404.
/// Network trouble leaves it unchecked.
pub fn check_available(l: Layer) {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(tls())
        .timeout_global(Some(Duration::from_secs(15)))
        .build()
        .into();
    match agent
        .get(format!("https://api.github.com/repos/{}", l.repo()))
        .header("User-Agent", UA)
        .header("Accept", "application/vnd.github+json")
        .call()
    {
        Ok(_) => mark_gone(l, false),
        Err(ureq::Error::StatusCode(404 | 451)) => mark_gone(l, true),
        // GitHub's limit for checks without an account, or no answer: ask the web page instead.
        Err(_) => match agent.get(format!("https://github.com/{}", l.repo())).header("User-Agent", UA).call() {
            Ok(_) => mark_gone(l, false),
            Err(ureq::Error::StatusCode(404 | 451)) => mark_gone(l, true),
            Err(_) => {}
        },
    }
}

pub fn set_layer(l: Layer) {
    let i = LAYERS.iter().position(|x| *x == l).unwrap_or(0);
    LAYER.store(i as u8, Ordering::Relaxed);
}

impl Layer {
    pub fn from_key(k: &str) -> Layer {
        LAYERS.iter().copied().find(|l| l.key().eq_ignore_ascii_case(k.trim())).unwrap_or(Layer::Larp)
    }
    /// Its name in settings.ini and on the command line (--play).
    pub fn key(self) -> &'static str {
        match self {
            Layer::Larp => "larp",
            Layer::LarpAmd => "larp-amd",
            Layer::Vodka => "vodka",
            Layer::ReVictory => "revictory",
            Layer::Bogdy => "bogdy",
        }
    }
    pub fn name(self) -> &'static str {
        if let Some(n) = crate::catalog::name(self) {
            return n;
        }
        match self {
            Layer::Larp => "LARP",
            Layer::LarpAmd => "Larp-AMD",
            Layer::Vodka => "VODKA",
            Layer::ReVictory => "ReVIctory",
            Layer::Bogdy => "VIctory Bogdy",
        }
    }
    /// One line for the runner list.
    pub fn blurb(self) -> &'static str {
        if let Some(b) = crate::catalog::blurb(self) {
            return b;
        }
        match self {
            Layer::Larp => "LarpCity's layer. NVIDIA and AMD builds, and test builds.",
            Layer::LarpAmd => "A fork of LARP made for AMD Radeon RX 6000 and newer. Works on NVIDIA and Intel too.",
            Layer::Vodka => "skuza's fork of LARP for NVIDIA RTX cards only. Hotwire adds its runtimes.",
            Layer::ReVictory => "Built on VIctory, for AMD and NVIDIA. Opens its own launcher, with its own settings.",
            Layer::Bogdy => "Built on VIctory, for AMD Radeon RX 6000 and newer (NVIDIA experimental). Needs PowerShell 7.",
        }
    }
    /// The graphics cards it is made for, as chips on the runner list.
    pub fn gpus(self) -> &'static [&'static str] {
        if let Some(g) = crate::catalog::gpus(self) {
            return g;
        }
        match self {
            Layer::Larp => &["NVIDIA", "AMD"],
            Layer::LarpAmd => &["AMD", "NVIDIA", "Intel"],
            Layer::Vodka => &["NVIDIA RTX"],
            Layer::ReVictory => &["AMD", "NVIDIA"],
            Layer::Bogdy => &["AMD", "NVIDIA (experimental)"],
        }
    }
    /// Which cards it is meant for: shown on the runner list.
    pub fn cards(self) -> &'static str {
        if let Some(c) = crate::catalog::cards(self) {
            return c;
        }
        match self {
            Layer::Larp => "NVIDIA · AMD",
            Layer::LarpAmd => "AMD · NVIDIA · Intel",
            Layer::Vodka => "NVIDIA RTX only",
            Layer::ReVictory => "AMD · NVIDIA",
            Layer::Bogdy => "AMD (NVIDIA experimental)",
        }
    }
    pub fn kind(self) -> Kind {
        match self {
            Layer::Larp | Layer::LarpAmd => Kind::Larp,
            Layer::Vodka => Kind::Vodka,
            Layer::ReVictory | Layer::Bogdy => Kind::Own,
        }
    }
    /// Hotwire starts it with the Play as settings (console, frame rate, intro), and its saves,
    /// cache and logs are in its folder.
    pub fn hotwire_starts(self) -> bool {
        self.kind() != Kind::Own
    }
    /// Where its releases are published: Hotwire's runner list can move it.
    pub fn repo(self) -> &'static str {
        crate::catalog::repo(self).unwrap_or(self.builtin_repo())
    }
    /// The repository built into this version of Hotwire.
    pub fn builtin_repo(self) -> &'static str {
        match self {
            Layer::Larp => "larpcity/larp",
            Layer::LarpAmd => "iceboerg00/larp-amd",
            Layer::Vodka => "skuza-oss/vodka",
            Layer::ReVictory => "ReTerryDavis/ReVIctory",
            Layer::Bogdy => "ByBogdy/victory-bogdy",
        }
    }
    /// Its key in Portwatch VI's data.
    pub fn portwatch_key(self) -> &'static str {
        match self {
            Layer::Larp => "cnf",
            Layer::LarpAmd => "larp-amd",
            Layer::Vodka => "vodka",
            Layer::ReVictory => "revictory",
            Layer::Bogdy => "victory-bogdy",
        }
    }
    /// The folder name used when none was chosen.
    pub fn folder(self) -> &'static str {
        match self {
            Layer::Larp => "Larp",
            Layer::LarpAmd => "Larp-AMD",
            Layer::Vodka => "VODKA",
            Layer::ReVictory => "ReVIctory",
            Layer::Bogdy => "VIctory-Bogdy",
        }
    }
    /// The runner's program inside its folder.
    pub fn exe(self, root: &Path) -> PathBuf {
        root.join(self.exe_rel())
    }
    /// The exe as it is written in messages, relative to the folder.
    pub fn exe_rel(self) -> &'static str {
        match self {
            Layer::Larp | Layer::LarpAmd => "bin\\larp.exe",
            Layer::Vodka => "vodka.exe",
            Layer::ReVictory => "victory.exe",
            Layer::Bogdy => "victory-amd.exe",
        }
    }
    /// Where the upscaler DLLs of `kind` (dlss, fsr) are.
    pub fn dll_dir(self, root: &Path, kind: &str) -> PathBuf {
        match self.kind() {
            Kind::Larp => root.join("bin").join(kind),
            _ => root.join(kind),
        }
    }
    /// For a file path inside a downloaded package: the package's top folder, if this is the
    /// runner's exe (bin\larp.exe, vodka.exe, victory.exe, victory-amd.exe).
    fn package_base(self, file: &Path) -> Option<PathBuf> {
        let name = file.file_name()?.to_string_lossy().to_string();
        let parent = || file.parent().map(Path::to_path_buf).unwrap_or_default();
        match self.kind() {
            Kind::Larp => {
                let in_bin = file.parent().and_then(Path::file_name).is_some_and(|n| n.eq_ignore_ascii_case("bin"));
                (name.eq_ignore_ascii_case("larp.exe") && in_bin).then(|| file.parent().and_then(Path::parent).map(Path::to_path_buf).unwrap_or_default())
            }
            _ => {
                let exe = self.exe_rel();
                name.eq_ignore_ascii_case(exe).then(parent)
            }
        }
    }
    /// The one build Hotwire installs for runners other than LARP (LARP has four: [`CHANNELS`]).
    fn only_channel(self) -> Option<&'static Channel> {
        OTHER_CHANNELS.iter().find(|c| c.layer == self)
    }
}

// ------------------------------------------------------------------ channels

pub struct Channel {
    pub key: &'static str,
    pub label: &'static str,
    pub layer: Layer,
    amd: bool,
    pub pre: bool,
}

/// LARP's builds.
pub const CHANNELS: [Channel; 4] = [
    Channel { key: "nvidia", label: "NVIDIA (stable)", layer: Layer::Larp, amd: false, pre: false },
    Channel { key: "nvidia-test", label: "NVIDIA (newest test)", layer: Layer::Larp, amd: false, pre: true },
    Channel { key: "amd", label: "AMD Radeon (stable)", layer: Layer::Larp, amd: true, pre: false },
    Channel { key: "amd-test", label: "AMD Radeon (newest test)", layer: Layer::Larp, amd: true, pre: true },
];

/// The other runners have one build each.
pub const OTHER_CHANNELS: [Channel; 4] = [
    Channel { key: "larp-amd", label: "Larp-AMD (stable)", layer: Layer::LarpAmd, amd: true, pre: false },
    Channel { key: "vodka", label: "VODKA (NVIDIA RTX)", layer: Layer::Vodka, amd: false, pre: false },
    Channel { key: "revictory", label: "ReVIctory (stable)", layer: Layer::ReVictory, amd: false, pre: false },
    Channel { key: "bogdy", label: "VIctory Bogdy (stable)", layer: Layer::Bogdy, amd: true, pre: false },
];

/// The other runners' test builds: their newest release, pre-releases included.
pub const OTHER_TEST_CHANNELS: [Channel; 4] = [
    Channel { key: "larp-amd-test", label: "Larp-AMD (newest test)", layer: Layer::LarpAmd, amd: true, pre: true },
    Channel { key: "vodka-test", label: "VODKA (newest test)", layer: Layer::Vodka, amd: false, pre: true },
    Channel { key: "revictory-test", label: "ReVIctory (newest test)", layer: Layer::ReVictory, amd: false, pre: true },
    Channel { key: "bogdy-test", label: "VIctory Bogdy (newest test)", layer: Layer::Bogdy, amd: true, pre: true },
];

/// The runners (other than LARP) the player gets test builds of, one bit each.
static TEST_BUILDS: AtomicU8 = AtomicU8::new(0);

pub fn wants_test(l: Layer) -> bool {
    TEST_BUILDS.load(Ordering::Relaxed) & bit(l) != 0
}

fn set_wants_test(l: Layer, on: bool) {
    if on {
        TEST_BUILDS.fetch_or(bit(l), Ordering::Relaxed);
    } else {
        TEST_BUILDS.fetch_and(!bit(l), Ordering::Relaxed);
    }
}

/// The build to install: the chosen LARP channel, or the chosen runner's build (stable, or its
/// newest test build when the player asked for those).
pub fn channel(key: &str) -> &'static Channel {
    channel_for(layer(), key)
}

pub fn channel_for(l: Layer, key: &str) -> &'static Channel {
    if let Some(c) = l.only_channel() {
        if wants_test(l) {
            return OTHER_TEST_CHANNELS.iter().find(|t| t.layer == l).unwrap_or(c);
        }
        return c;
    }
    CHANNELS.iter().find(|c| c.key == key).unwrap_or(&CHANNELS[0])
}

impl Channel {
    fn matches(&self, asset: &str) -> bool {
        let a = asset.to_ascii_lowercase();
        match self.layer {
            Layer::Vodka => a == "vodka-win64.zip",
            Layer::LarpAmd => a.starts_with("larp-amd") && a.ends_with(".zip"),
            Layer::ReVictory => a == "victory.exe",
            Layer::Bogdy => a.starts_with("victory-bogdy-") && a.contains("-windows-x64") && a.ends_with(".zip"),
            Layer::Larp => {
                if !a.starts_with("larp-v") {
                    false
                } else if self.amd {
                    a.ends_with("-windows-amd-full.zip")
                } else {
                    a.ends_with("-windows-full.zip") || a.ends_with("-windows-nvidia-full.zip")
                }
            }
        }
    }
}

// ------------------------------------------------------------------ paths + settings

pub fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn default_root() -> PathBuf {
    default_root_of(layer())
}

static RUNNERS_DIR: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

/// HotwireLauncher\Runners beside Hotwire.exe.
pub fn default_runners_dir() -> PathBuf {
    exe_dir().join("HotwireLauncher").join("Runners")
}

/// The one folder runners are installed into: the player's choice, or HotwireLauncher\Runners.
pub fn runners_dir() -> PathBuf {
    RUNNERS_DIR.lock().unwrap().clone().unwrap_or_else(default_runners_dir)
}

pub fn set_runners_dir(d: Option<PathBuf>) {
    *RUNNERS_DIR.lock().unwrap() = d;
}

/// Where Hotwire installs runner `l` when no folder is chosen: in the Runners folder. A copy
/// Hotwire 1.3 and older put beside Hotwire.exe is still found there.
pub fn default_root_of(l: Layer) -> PathBuf {
    let new = runners_dir().join(l.folder());
    let old = exe_dir().join(l.folder());
    if !is_folder(l, &new) && is_folder(l, &old) {
        old
    } else {
        new
    }
}

/// Moves a runner's folder to `to`, which must not exist yet (or be empty). Only on the same
/// drive: it is renamed, so nothing is copied and nothing can be left half moved.
pub fn move_folder(from: &Path, to: &Path) -> Res<()> {
    if to.starts_with(from) {
        return Err(format!("{} is inside {}.", to.display(), from.display()));
    }
    if to.exists() {
        let empty = fs::read_dir(to).map(|mut r| r.next().is_none()).unwrap_or(false);
        if !empty {
            return Err(format!("{} already exists. Move or rename it first.", to.display()));
        }
        fs::remove_dir(to).map_err(|e| e.to_string())?;
    }
    if let Some(p) = to.parent() {
        fs::create_dir_all(p).map_err(|e| e.to_string())?;
    }
    fs::rename(from, to).map_err(|e| {
        if e.raw_os_error() == Some(17) {
            format!("{} is on another drive than the Runners folder. Move it yourself, or choose a Runners folder on the same drive in Settings.", from.display())
        } else {
            format!("Couldn't move {}: {e}. Close the runner and any window showing that folder, then try again.", from.display())
        }
    })
}

/// %LOCALAPPDATA%\Hotwire: Hotwire's settings, downloads and backups, so only Hotwire.exe
/// sits in the folder it is started from.
pub fn app_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(exe_dir);
    base.join("Hotwire")
}

/// Where downloads are unpacked: removed again after each install or repair.
pub fn download_dir() -> PathBuf {
    app_dir().join("download")
}

fn backup_root() -> PathBuf {
    app_dir().join("backup")
}

pub fn backup_root_display() -> String {
    backup_root().display().to_string()
}

fn read_ini(path: &Path) -> BTreeMap<String, String> {
    let mut m = BTreeMap::new();
    if let Ok(s) = fs::read_to_string(path) {
        for line in s.lines() {
            if let Some((k, v)) = line.split_once('=') {
                m.insert(k.trim().to_string(), v.trim().to_string());
            }
        }
    }
    m
}

fn write_ini(path: &Path, m: &BTreeMap<String, String>) -> Res<()> {
    let s: String = m.iter().map(|(k, v)| format!("{k}={v}\r\n")).collect();
    fs::write(path, s).map_err(err)
}

#[derive(Clone)]
pub struct Settings {
    /// The chosen runner's key: "larp", "larp-amd", "vodka", "revictory" or "bogdy".
    pub layer: String,
    /// Each runner's folder, by its key.
    pub dirs: BTreeMap<String, PathBuf>,
    pub channel: String,
    pub console: String,
    pub auto_update: bool,
    pub intro: bool,
    /// "<folder>|<time>" of a save the player said No to importing, so we don't ask again.
    pub ignored_save: String,
    /// Install new versions of Hotwire itself by itself.
    pub auto_self: bool,
    /// While `--play` runs another runner: the runner to keep in settings.ini.
    pub saved_layer: Option<String>,
    /// Hotwire has never been set up on this PC (there is no settings.ini yet).
    pub first: bool,
    /// Runners the player removed from their list (by key). Their files are kept.
    pub hidden: BTreeSet<String>,
    /// The folder runners are installed into, if the player chose one (else HotwireLauncher\Runners).
    pub runners_dir: Option<PathBuf>,
    /// Runners other than LARP whose test builds the player wants (by key).
    pub test_builds: BTreeSet<String>,
    /// Copy the saves before each start and each update.
    pub save_copies: bool,
    /// The Other runner in use, by its key in others.json. None: `layer` is.
    pub other: Option<String>,
    /// While `--play` runs another runner: the `other` to keep in settings.ini.
    pub saved_other: Option<Option<String>>,
}

impl Settings {
    fn file() -> PathBuf {
        app_dir().join("settings.ini")
    }

    /// Just the save copies choice, for worker threads.
    pub fn load_save_copies() -> bool {
        read_ini(&Self::file()).get("saveCopies").is_none_or(|v| v != "0")
    }

    pub fn load() -> Self {
        let first = !Self::file().is_file();
        let m = read_ini(&Self::file());
        let get = |k: &str| m.get(k).filter(|v| !v.is_empty()).cloned();
        let layer = Layer::from_key(&get("layer").unwrap_or_default());
        set_layer(layer);
        let dirs = LAYERS.iter().filter_map(|l| get(&Self::dir_key(*l)).map(|d| (l.key().to_string(), PathBuf::from(d)))).collect();
        let runners_dir = get("runnersDir").map(PathBuf::from);
        set_runners_dir(runners_dir.clone());
        let test_builds: BTreeSet<String> = get("testBuilds").map(|v| v.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()).unwrap_or_default();
        for l in LAYERS {
            set_wants_test(l, l != Layer::Larp && test_builds.contains(l.key()));
        }
        Settings {
            layer: layer.key().into(),
            dirs,
            channel: get("channel").unwrap_or_else(|| detect_channel().to_string()),
            console: get("console").unwrap_or_else(|| "series-x".into()),
            auto_update: get("autoUpdate").map(|v| v != "0").unwrap_or(true),
            intro: get("intro").map(|v| v == "1").unwrap_or(false),
            ignored_save: get("ignoredSave").unwrap_or_default(),
            auto_self: get("autoUpdateHotwire").map(|v| v != "0").unwrap_or(true),
            saved_layer: None,
            first,
            hidden: get("hidden").map(|v| v.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()).unwrap_or_default(),
            runners_dir,
            test_builds,
            save_copies: get("saveCopies").map(|v| v != "0").unwrap_or(true),
            other: get("other"),
            saved_other: None,
        }
    }

    /// Test builds on or off for a runner: for LARP its channel, for the others their own choice.
    pub fn set_test(&mut self, l: Layer, on: bool) {
        if l == Layer::Larp {
            let amd = self.channel.starts_with("amd");
            self.channel = match (amd, on) {
                (true, true) => "amd-test",
                (true, false) => "amd",
                (false, true) => "nvidia-test",
                (false, false) => "nvidia",
            }
            .into();
        } else if on {
            self.test_builds.insert(l.key().into());
        } else {
            self.test_builds.remove(l.key());
        }
        set_wants_test(l, l != Layer::Larp && on);
    }

    pub fn save(&self) {
        let mut m = BTreeMap::new();
        m.insert("layer".into(), self.saved_layer.clone().unwrap_or_else(|| self.layer.clone()));
        for l in LAYERS {
            if let Some(d) = self.dirs.get(l.key()) {
                m.insert(Self::dir_key(l), d.display().to_string());
            }
        }
        m.insert("channel".into(), self.channel.clone());
        m.insert("console".into(), self.console.clone());
        m.insert("autoUpdate".into(), if self.auto_update { "1" } else { "0" }.into());
        m.insert("intro".into(), if self.intro { "1" } else { "0" }.into());
        m.insert("autoUpdateHotwire".into(), if self.auto_self { "1" } else { "0" }.into());
        if !self.ignored_save.is_empty() {
            m.insert("ignoredSave".into(), self.ignored_save.clone());
        }
        if !self.hidden.is_empty() {
            m.insert("hidden".into(), self.hidden.iter().cloned().collect::<Vec<_>>().join(","));
        }
        if let Some(d) = &self.runners_dir {
            m.insert("runnersDir".into(), d.display().to_string());
        }
        if !self.test_builds.is_empty() {
            m.insert("testBuilds".into(), self.test_builds.iter().cloned().collect::<Vec<_>>().join(","));
        }
        if !self.save_copies {
            m.insert("saveCopies".into(), "0".into());
        }
        if let Some(k) = self.saved_other.as_ref().unwrap_or(&self.other) {
            m.insert("other".into(), k.clone());
        }
        let _ = fs::create_dir_all(app_dir());
        let _ = write_ini(&Self::file(), &m);
    }

    pub fn layer(&self) -> Layer {
        Layer::from_key(&self.layer)
    }

    /// The settings.ini key of a runner's folder (larpDir and vodkaDir as in Hotwire 1.1).
    fn dir_key(l: Layer) -> String {
        match l {
            Layer::Larp => "larpDir".into(),
            Layer::Vodka => "vodkaDir".into(),
            _ => format!("dir.{}", l.key()),
        }
    }

    /// The folder of the chosen runner, if one was chosen.
    pub fn dir(&self) -> Option<&PathBuf> {
        self.dir_of(self.layer())
    }

    pub fn dir_of(&self, l: Layer) -> Option<&PathBuf> {
        self.dirs.get(l.key())
    }

    pub fn set_dir(&mut self, d: PathBuf) {
        self.dirs.insert(self.layer.clone(), d);
    }

    pub fn set_dir_of(&mut self, l: Layer, d: PathBuf) {
        self.dirs.insert(l.key().into(), d);
    }

    pub fn root(&self) -> PathBuf {
        self.dir().cloned().unwrap_or_else(default_root)
    }

    /// A runner's folder, chosen or not.
    pub fn root_of(&self, l: Layer) -> PathBuf {
        self.dir_of(l).cloned().unwrap_or_else(|| default_root_of(l))
    }
}

// ------------------------------------------------------------------ system

#[derive(Clone, Default)]
pub struct Gpu {
    pub name: String,
    pub driver: String,
    pub nvidia: bool,
    pub amd: bool,
}

fn hidden(cmd: &mut Command) -> &mut Command {
    cmd.creation_flags(CREATE_NO_WINDOW)
}

pub fn gpu() -> Gpu {
    let out = hidden(Command::new("powershell.exe").args([
        "-NoProfile",
        "-Command",
        "Get-CimInstance Win32_VideoController | ForEach-Object { $_.Name + '|' + $_.DriverVersion }",
    ]))
    .output();
    let text = out.map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
    let all: Vec<Gpu> = text
        .lines()
        .filter_map(|l| l.trim().split_once('|'))
        .map(|(n, d)| {
            let lower = n.to_ascii_lowercase();
            Gpu {
                name: n.to_string(),
                driver: d.to_string(),
                nvidia: lower.contains("nvidia"),
                amd: lower.contains("amd") || lower.contains("radeon"),
            }
        })
        .collect();
    // Prefer the NVIDIA card, then a Radeon that isn't the integrated "Radeon(TM) Graphics".
    let pick = all
        .iter()
        .find(|g| g.nvidia)
        .or_else(|| all.iter().find(|g| g.amd && g.name != "AMD Radeon(TM) Graphics"))
        .or_else(|| all.first())
        .cloned();
    let Some(mut g) = pick else { return Gpu { name: "unknown".into(), ..Default::default() } };
    for p in ["NVIDIA GeForce ", "NVIDIA ", "AMD "] {
        if let Some(rest) = g.name.strip_prefix(p) {
            g.name = rest.to_string();
            break;
        }
    }
    g.name = g.name.replace("(TM)", "").trim().to_string();
    if g.nvidia {
        // Windows driver 32.0.16.2114 is NVIDIA driver 621.14.
        let parts: Vec<&str> = g.driver.split('.').collect();
        if parts.len() == 4 {
            let s = format!("{}{}", parts[2], parts[3]);
            if s.len() >= 5 {
                let s = &s[s.len() - 5..];
                g.driver = format!("{}.{}", &s[..3], &s[3..]);
            }
        }
    }
    g
}

pub fn detect_channel() -> &'static str {
    let g = gpu();
    if g.amd && !g.nvidia { "amd" } else { "nvidia" }
}

/// A folder of the chosen layer: bin\larp.exe, or vodka.exe.
pub fn is_larp_folder(d: &Path) -> bool {
    is_folder(layer(), d)
}

pub fn is_folder(l: Layer, d: &Path) -> bool {
    if !l.exe(d).is_file() {
        return false;
    }
    // LARP and Larp-AMD have the same layout: tell them apart.
    match l {
        Layer::Larp => !is_larp_amd(d),
        Layer::LarpAmd => is_larp_amd(d),
        _ => true,
    }
}

/// A Larp-AMD folder: Hotwire wrote so when it installed it, or the package's BUILD.txt says so.
fn is_larp_amd(d: &Path) -> bool {
    match read_ini(&installed_file(d)).get("layer") {
        Some(k) => k == Layer::LarpAmd.key(),
        None => fs::read_to_string(d.join("BUILD.txt")).is_ok_and(|s| s.contains("larp-amd")),
    }
}

/// Looks a few folders deep in the usual places for existing folders of the chosen layer.
pub fn find_existing_larp_folders() -> Vec<PathBuf> {
    find_folders(&[layer()])
}

/// Every runner folder on this PC that Hotwire can find, with its runner, newest first.
pub fn find_runner_folders() -> Vec<(Layer, PathBuf)> {
    // Other runners are built on these runners and look like them, but aren't a copy of one. In
    // the Runners folder, only the folders named after Hotwire's own runners are theirs.
    let others = exe_dir().join("Other runners");
    let rd = runners_dir();
    let other = |d: &PathBuf| d.starts_with(&others) || (d.starts_with(&rd) && !LAYERS.iter().any(|l| *d == rd.join(l.folder())));
    find_folders(&LAYERS).into_iter().filter(|d| !other(d)).filter_map(|d| LAYERS.into_iter().find(|l| is_folder(*l, &d)).map(|l| (l, d))).collect()
}

/// Folders that can hold saves to copy in: LARP and VODKA folders, and the data folders VODKA's
/// own launcher and vodka.exe use when started without Hotwire.
pub fn find_save_sources() -> Vec<PathBuf> {
    let mut v = find_folders(&[Layer::Larp, Layer::LarpAmd, Layer::Vodka]);
    for (var, sub) in [("APPDATA", "app.skuza.vodka"), ("LOCALAPPDATA", "larp")] {
        if let Some(b) = std::env::var_os(var) {
            v.push(PathBuf::from(b).join(sub));
        }
    }
    v
}

fn find_folders(layers: &[Layer]) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(home) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
        for d in ["Downloads", "Desktop", "Documents"] {
            roots.push(home.join(d));
        }
    }
    roots.push(exe_dir());
    roots.push(runners_dir());
    for letter in b'C'..=b'Z' {
        for n in ["Games", "Larp", "LARP"] {
            roots.push(PathBuf::from(format!("{}:\\{}", letter as char, n)));
        }
    }
    // VODKA-Setup.exe installs per user.
    if let Some(b) = std::env::var_os("LOCALAPPDATA") {
        roots.push(PathBuf::from(b).join("Programs"));
    }
    for n in ["VODKA", "Vodka", "Larp-AMD", "ReVIctory", "VIctory-Bogdy"] {
        for letter in b'C'..=b'Z' {
            roots.push(PathBuf::from(format!("{}:\\{}", letter as char, n)));
        }
    }
    let mut found = Vec::new();
    let mut budget = 6000;
    for r in roots {
        scan(&r, 0, layers, &mut found, &mut budget);
    }
    let dl = download_dir();
    found.retain(|d| !d.starts_with(&dl));
    found.sort();
    found.dedup();
    let exe_time = |d: &PathBuf| layers.iter().find(|l| is_folder(**l, d)).and_then(|l| fs::metadata(l.exe(d)).and_then(|m| m.modified()).ok());
    found.sort_by_key(|d| std::cmp::Reverse(exe_time(d)));
    found
}

fn scan(dir: &Path, depth: u32, layers: &[Layer], found: &mut Vec<PathBuf>, budget: &mut i32) {
    *budget -= 1;
    if *budget <= 0 || !dir.is_dir() {
        return;
    }
    if layers.iter().any(|l| is_folder(*l, dir)) {
        found.push(dir.to_path_buf());
        return;
    }
    if depth >= 3 {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if p.is_dir() && !name.starts_with('.') && name != "node_modules" {
            scan(&p, depth + 1, layers, found, budget);
        }
    }
}

pub fn count_dlls(root: &Path, sub: &str) -> usize {
    fs::read_dir(layer().dll_dir(root, sub))
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("dll")))
                .count()
        })
        .unwrap_or(0)
}

/// The upscaler DLLs LARP loads from bin\dlss (NVIDIA) and bin\fsr (AMD), and what each one does.
pub fn dll_names(kind: &str) -> &'static [(&'static str, &'static str)] {
    if kind == "fsr" {
        &[
            ("amd_fidelityfx_upscaler_dx12.dll", "FSR upscaling"),
            ("amd_fidelityfx_framegeneration_dx12.dll", "FSR frame generation"),
            ("amd_fidelityfx_loader_dx12.dll", "FidelityFX loader"),
        ]
    } else {
        &[
            ("nvngx_dlss.dll", "DLSS Super Resolution (upscaling)"),
            ("nvngx_dlssg.dll", "DLSS Frame Generation"),
            ("nvngx_dlssd.dll", "DLSS Ray Reconstruction"),
        ]
    }
}

#[derive(Clone, Default)]
pub struct Dll {
    pub name: String,
    pub what: String,
    /// The file's size, or None when it is missing.
    pub size: Option<u64>,
}

/// Every DLL LARP expects in bin\<kind>, found or not, then any other DLL that is there.
pub fn dlls(root: &Path, kind: &str) -> Vec<Dll> {
    let dir = layer().dll_dir(root, kind);
    let mut present: Vec<(String, u64)> = fs::read_dir(&dir)
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("dll")))
                .map(|e| (e.file_name().to_string_lossy().to_string(), e.metadata().map(|m| m.len()).unwrap_or(0)))
                .collect()
        })
        .unwrap_or_default();
    let mut out: Vec<Dll> = dll_names(kind)
        .iter()
        .map(|(n, what)| {
            let at = present.iter().position(|(p, _)| p.eq_ignore_ascii_case(n));
            Dll { name: n.to_string(), what: what.to_string(), size: at.map(|i| present.remove(i).1) }
        })
        .collect();
    present.sort();
    out.extend(present.into_iter().map(|(n, s)| Dll { name: n, what: "Other DLL".into(), size: Some(s) }));
    out
}

/// Copies `from` into bin\<kind> as `name`. The file must have exactly that name.
pub fn add_dll(root: &Path, kind: &str, name: &str, from: &Path) -> Res<()> {
    let picked = from.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    if !picked.eq_ignore_ascii_case(name) {
        return Err(format!("That file is {picked}, not {name}. Pick the file with exactly that name."));
    }
    let dir = layer().dll_dir(root, kind);
    fs::create_dir_all(&dir).map_err(err)?;
    fs::copy(from, dir.join(name)).map(|_| ()).map_err(err)
}

// ------------------------------------------------------------------ installed version

fn installed_file(root: &Path) -> PathBuf {
    root.join(".launcher-installed.ini")
}

pub fn installed_tag(root: &Path) -> Option<String> {
    if !is_larp_folder(root) {
        return None;
    }
    read_ini(&installed_file(root)).get("tag").filter(|t| !t.is_empty()).cloned()
}

/// The version of runner `l` installed in `root`.
pub fn installed_tag_for(l: Layer, root: &Path) -> Option<String> {
    if !is_folder(l, root) {
        return None;
    }
    read_ini(&installed_file(root)).get("tag").filter(|t| !t.is_empty()).cloned()
}

/// Every run of exactly 64 hex digits in a text.
fn hex64_runs(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_hexdigit() {
            let start = i;
            while i < b.len() && b[i].is_ascii_hexdigit() {
                i += 1;
            }
            if i - start == 64 {
                out.push(s[start..i].to_ascii_uppercase());
            }
        } else {
            i += 1;
        }
    }
    out
}

/// A version like v1.2.3 or v1.2.3-amd.2 in a folder path.
fn version_in_path(p: &Path) -> Option<String> {
    let s = p.display().to_string();
    let b = s.as_bytes();
    for i in 0..b.len() {
        let boundary = i == 0 || !b[i - 1].is_ascii_alphanumeric();
        if b[i] != b'v' || !boundary {
            continue;
        }
        let rest = &s[i + 1..];
        let ver: String = rest.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
        let ver = ver.trim_end_matches('.');
        if ver.split('.').count() == 3 && ver.split('.').all(|x| !x.is_empty()) {
            let mut tag = format!("v{ver}");
            let after = &rest[ver.len()..];
            if let Some(a) = after.strip_prefix("-amd") {
                tag.push_str("-amd");
                if let Some(n) = a.strip_prefix('.') {
                    let n: String = n.chars().take_while(|c| c.is_ascii_digit()).collect();
                    if !n.is_empty() {
                        tag.push('.');
                        tag.push_str(&n);
                    }
                }
            }
            return Some(tag);
        }
    }
    None
}

/// For a Larp folder Hotwire didn't install: match bin\larp.exe against the larp.exe
/// SHA-256 each release lists, then fall back to a version in the folder path.
/// VODKA's releases list no exe hashes, so a VODKA folder Hotwire didn't install stays unknown
/// until Hotwire updates it.
pub fn identify_installed(root: &Path, releases: &[Release]) -> Option<String> {
    if layer() == Layer::LarpAmd {
        // BUILD.txt: "larp.exe built from github.com/iceboerg00/larp-amd, tag amd-4.6.1, ..."
        let s = fs::read_to_string(root.join("BUILD.txt")).ok()?;
        let tag = s.split(", ").find_map(|p| p.strip_prefix("tag "))?.trim().to_string();
        releases.iter().any(|r| r.tag_name == tag).then_some(())?;
        let mut m = BTreeMap::new();
        m.insert("tag".to_string(), tag.clone());
        m.insert("layer".to_string(), Layer::LarpAmd.key().to_string());
        let _ = write_ini(&installed_file(root), &m);
        return Some(tag);
    }
    if layer() != Layer::Larp {
        return None;
    }
    let exe = root.join("bin").join("larp.exe");
    let hash = sha256_file(&exe).ok()?;
    let tag = releases
        .iter()
        .find(|r| hex64_runs(r.body.as_deref().unwrap_or("")).contains(&hash))
        .map(|r| r.tag_name.clone())
        .or_else(|| version_in_path(root))?;
    let mut m = BTreeMap::new();
    m.insert("tag".to_string(), tag.clone());
    m.insert("sha256".to_string(), hash);
    let _ = write_ini(&installed_file(root), &m);
    Some(tag)
}

// ------------------------------------------------------------------ GitHub

#[derive(Deserialize, Clone, Debug)]
pub struct Asset {
    pub name: String,
    pub browser_download_url: String,
    pub size: u64,
    pub digest: Option<String>,
}

#[derive(Deserialize, Clone)]
pub struct Release {
    pub tag_name: String,
    pub body: Option<String>,
    pub draft: bool,
    pub prerelease: bool,
    pub published_at: Option<String>,
    pub assets: Vec<Asset>,
}

impl Release {
    /// A test build: one marked pre-release, except AMD builds. The LARP team marks every AMD
    /// build a pre-release, so a plain `-amd` or `-amd.N` tag counts as AMD's stable build.
    pub fn is_test(&self) -> bool {
        if !self.prerelease {
            return false;
        }
        let tag = self.tag_name.to_ascii_lowercase();
        let Some(dash) = tag.find('-') else { return true };
        let suffix = &tag[dash..];
        let amd_stable = suffix == "-amd"
            || suffix.strip_prefix("-amd.").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        !amd_stable
    }
}

pub struct Found {
    pub release: Release,
    pub asset: Asset,
}

/// HTTPS through Windows' own TLS (SChannel): nothing to compile in C.
fn tls() -> ureq::tls::TlsConfig {
    ureq::tls::TlsConfig::builder().provider(ureq::tls::TlsProvider::NativeTls).build()
}

/// GET a text file over HTTPS (for Portwatch VI's data).
pub fn http_get_text(url: &str) -> Res<String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(tls())
        .timeout_global(Some(Duration::from_secs(20)))
        .build()
        .into();
    let mut resp = agent.get(url).header("User-Agent", UA).call().map_err(err)?;
    resp.body_mut().with_config().limit(8 << 20).read_to_string().map_err(err)
}

pub fn fetch_releases() -> Res<Vec<Release>> {
    fetch_releases_for(layer())
}

pub fn fetch_releases_for(l: Layer) -> Res<Vec<Release>> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(tls())
        .timeout_global(Some(Duration::from_secs(25)))
        .build()
        .into();
    let mut resp = match agent
        .get(format!("https://api.github.com/repos/{}/releases?per_page=40", l.repo()))
        .header("User-Agent", UA)
        .header("Accept", "application/vnd.github+json")
        .call()
    {
        Ok(r) => r,
        Err(ureq::Error::StatusCode(404 | 451)) => {
            mark_gone(l, true);
            return Err(gone_text(l));
        }
        Err(e) => return Err(err(e)),
    };
    mark_gone(l, false);
    let text = resp.body_mut().read_to_string().map_err(err)?;
    let list = parse_releases(&text)?;
    let cache = releases_cache(l);
    if cache.parent().is_some_and(|d| fs::create_dir_all(d).is_ok()) {
        let _ = fs::write(&cache, &text);
    }
    Ok(list)
}

/// Why a repository's releases couldn't be had.
pub enum RepoError {
    /// 404 or 451: removed, made private or blocked.
    Gone,
    Other(String),
}

/// The releases of any GitHub repository ("owner/name"), newest first (for Other runners).
pub fn fetch_repo_releases(repo: &str) -> Result<Vec<Release>, RepoError> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(tls())
        .timeout_global(Some(Duration::from_secs(25)))
        .build()
        .into();
    let mut resp = match agent
        .get(format!("https://api.github.com/repos/{repo}/releases?per_page=15"))
        .header("User-Agent", UA)
        .header("Accept", "application/vnd.github+json")
        .call()
    {
        Ok(r) => r,
        Err(ureq::Error::StatusCode(404 | 451)) => return Err(RepoError::Gone),
        Err(ureq::Error::StatusCode(403 | 429)) => return Err(RepoError::Other("GitHub's limit for checks without an account is used up for now. Try again in an hour.".into())),
        Err(e) => return Err(RepoError::Other(err(e))),
    };
    let text = resp.body_mut().read_to_string().map_err(|e| RepoError::Other(err(e)))?;
    parse_releases(&text).map_err(RepoError::Other)
}

pub fn find_latest(releases: &[Release], ch: &Channel) -> Option<Found> {
    releases.iter().filter(|r| ch.pre || !r.is_test()).find_map(|r| {
        r.assets
            .iter()
            .find(|a| ch.matches(&a.name))
            .map(|a| Found { release: r.clone(), asset: a.clone() })
    })
}

/// The release with this tag, and its package for the channel's GPU maker.
pub fn find_tag(releases: &[Release], tag: &str, ch: &Channel) -> Option<Found> {
    let r = releases.iter().find(|r| r.tag_name == tag)?;
    r.assets.iter().find(|a| ch.matches(&a.name)).map(|a| Found { release: r.clone(), asset: a.clone() })
}

pub fn expected_hash(f: &Found) -> Option<String> {
    if let Some(h) = f.asset.digest.as_deref().and_then(|d| d.strip_prefix("sha256:")) {
        if h.len() == 64 && h.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Some(h.to_ascii_uppercase());
        }
    }
    // Fall back to the SHA-256 table in the release notes: the first hash after the file name.
    let body = f.release.body.as_deref().unwrap_or("");
    let at = body.find(&f.asset.name)?;
    hex64_runs(&body[at..]).into_iter().next()
}

pub fn sha256_file(p: &Path) -> Res<String> {
    let mut file = fs::File::open(p).map_err(err)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buf).map_err(err)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02X}")).collect())
}

/// Downloads to `dest`, calling `progress(done, total)` as it goes.
pub fn download(url: &str, dest: &Path, size_hint: u64, mut progress: impl FnMut(u64, u64)) -> Res<()> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(tls())
        .timeout_connect(Some(Duration::from_secs(20)))
        .build()
        .into();
    let mut resp = agent.get(url).header("User-Agent", UA).call().map_err(err)?;
    let total = resp.body().content_length().unwrap_or(size_hint);
    let mut reader = resp.body_mut().as_reader();
    let mut out = fs::File::create(dest).map_err(err)?;
    let mut buf = vec![0u8; 256 * 1024];
    let mut done = 0u64;
    loop {
        let n = reader.read(&mut buf).map_err(err)?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n]).map_err(err)?;
        done += n as u64;
        progress(done, total);
    }
    out.flush().map_err(err)
}

/// Release notes as plain lines (text, is_heading): the part above "Thank you" / build metadata.
pub fn notes_lines(body: &str) -> Vec<(String, bool)> {
    let mut out: Vec<(String, bool)> = Vec::new();
    for raw in body.replace('\r', "").lines() {
        let l = raw.trim_end();
        let head = l.starts_with('#');
        let mut t = l.trim_start_matches('#').trim_start().to_string();
        if head {
            let low = t.to_ascii_lowercase();
            if low.starts_with("thank you") || low.starts_with("build metadata") || low.starts_with("which file") {
                break;
            }
        }
        if t == "---" {
            continue;
        }
        // Tables: drop the |---|---| line and show the cells with dots between them.
        if t.trim_start().starts_with('|') {
            if t.chars().all(|c| matches!(c, '|' | '-' | ':' | ' ')) {
                continue;
            }
            let cells: Vec<&str> = t.trim().trim_matches('|').split('|').map(str::trim).collect();
            t = cells.join("  ·  ");
        }
        if let Some(x) = t.strip_prefix("> ").or_else(|| t.strip_prefix('>')) {
            t = x.to_string();
        }
        if let Some(x) = t.strip_prefix("[!") {
            if let Some((kind, rest)) = x.split_once(']') {
                t = format!("{kind}:{rest}");
            }
        }
        t = strip_links(&t).replace("**", "").replace('`', "");
        let indent = t.len() - t.trim_start().len();
        if let Some(x) = t.trim_start().strip_prefix("- ").or_else(|| t.trim_start().strip_prefix("* ")) {
            t = format!("{}•  {x}", " ".repeat(indent));
        }
        if t.trim().is_empty() && out.last().is_none_or(|(p, _)| p.is_empty()) {
            continue;
        }
        out.push((if t.trim().is_empty() { String::new() } else { t }, head));
        if out.len() > 160 {
            break;
        }
    }
    out
}

/// [text](url) -> text
fn strip_links(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(open) = rest.find('[') {
        let Some(close) = rest[open..].find("](").map(|c| open + c) else { break };
        let Some(end) = rest[close..].find(')').map(|e| close + e) else { break };
        out.push_str(&rest[..open]);
        out.push_str(&rest[open + 1..close]);
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    out
}

// ------------------------------------------------------------------ install + backup

/// The shallowest package top folder under `dir`: the one holding the layer's exe.
fn walk_find_base(l: Layer, dir: &Path, best: &mut Option<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk_find_base(l, &p, best);
        } else if let Some(b) = l.package_base(&p) {
            if best.as_ref().is_none_or(|x| b.as_os_str().len() < x.as_os_str().len()) {
                *best = Some(b);
            }
        }
    }
}

fn not_in_download(l: Layer) -> String {
    format!("{} was not found in the download. Nothing was changed.", l.exe_rel())
}

/// VODKA's replacement shaders: a folder an update replaces as a whole, so shaders a newer
/// release dropped don't stay behind (VODKA warns about files it doesn't know in there).
const VODKA_SHADERS: &str = "shader-replace";

struct Copier<'a> {
    root: &'a Path,
    backup: Option<PathBuf>,
    backed_up: usize,
}

impl Copier<'_> {
    /// Copies root\rel into the backup, if there is one.
    fn backup_only(&mut self, rel: &Path) -> Res<()> {
        if let Some(b) = &self.backup {
            let bp = b.join(rel);
            if let Some(parent) = bp.parent() {
                fs::create_dir_all(parent).map_err(err)?;
            }
            fs::copy(self.root.join(rel), &bp).map_err(err)?;
            self.backed_up += 1;
        }
        Ok(())
    }

    fn file(&mut self, from: &Path, rel: &Path, overwrite: bool) -> Res<()> {
        let to = self.root.join(rel);
        if to.exists() {
            if !overwrite {
                return Ok(());
            }
            self.backup_only(rel)?;
            if let Ok(meta) = fs::metadata(&to) {
                let mut perm = meta.permissions();
                #[allow(clippy::permissions_set_readonly_false)]
                perm.set_readonly(false);
                let _ = fs::set_permissions(&to, perm);
            }
        }
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent).map_err(err)?;
        }
        fs::copy(from, &to).map(|_| ()).map_err(|e| format!("{}: {e}", rel.display()))
    }

    fn tree(&mut self, src: &Path, rel: &Path, overwrite: bool) -> Res<()> {
        fs::create_dir_all(self.root.join(rel)).map_err(err)?;
        for e in fs::read_dir(src).map_err(err)?.flatten() {
            let p = e.path();
            let r = rel.join(e.file_name());
            if p.is_dir() {
                self.tree(&p, &r, overwrite)?;
            } else {
                self.file(&p, &r, overwrite)?;
            }
        }
        Ok(())
    }
}

/// Installs a downloaded (and hash-checked) FULL zip into `root`. The files it replaces are
/// backed up first; the player's folders and settings are only added to, never overwritten.
pub fn install_from_zip(zip_path: &Path, root: &Path, new_tag: &str, sha: &str, old_tag: Option<&str>) -> Res<usize> {
    let work = zip_path.parent().ok_or("bad download path")?;
    let ex = work.join("x");
    let _ = fs::remove_dir_all(&ex);
    let l = layer();
    if is_zip(zip_path) {
        let file = fs::File::open(zip_path).map_err(err)?;
        zip::ZipArchive::new(file).map_err(err)?.extract(&ex).map_err(err)?;
    } else {
        // A runner released as one exe (ReVIctory's victory.exe).
        fs::create_dir_all(&ex).map_err(err)?;
        fs::copy(zip_path, ex.join(zip_path.file_name().ok_or("bad download path")?)).map_err(err)?;
    }

    let mut src = None;
    walk_find_base(l, &ex, &mut src);
    let src = src.ok_or_else(|| not_in_download(l))?;

    let mut backup = None;
    if is_larp_folder(root) {
        let br = backup_root();
        let _ = fs::remove_dir_all(&br);
        fs::create_dir_all(br.join("files")).map_err(err)?;
        let mut m = BTreeMap::new();
        m.insert("tag".to_string(), old_tag.unwrap_or("unknown").to_string());
        m.insert("larpDir".to_string(), root.display().to_string());
        m.insert("replacedBy".to_string(), new_tag.to_string());
        write_ini(&br.join("backup.ini"), &m)?;
        backup = Some(br.join("files"));
    }

    fs::create_dir_all(root).map_err(err)?;
    let mut c = Copier { root, backup, backed_up: 0 };
    let shaders = root.join(VODKA_SHADERS);
    if l == Layer::Vodka && src.join(VODKA_SHADERS).is_dir() && shaders.is_dir() {
        // Backed up through the copier (so Restore puts them back), then removed.
        if c.backup.is_some() {
            let mut b = Copier { root: &shaders, backup: c.backup.as_ref().map(|b| b.join(VODKA_SHADERS)), backed_up: 0 };
            let mut files = Vec::new();
            walk_files(&shaders, &mut files);
            for f in files {
                if let Ok(rel) = f.strip_prefix(&shaders) {
                    b.backup_only(rel)?;
                }
            }
            c.backed_up += b.backed_up;
        }
        fs::remove_dir_all(&shaders).map_err(|e| format!("{VODKA_SHADERS}: {e}"))?;
    }
    for e in fs::read_dir(&src).map_err(err)?.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if p.is_dir() {
            let keep = KEEP_DIRS.iter().any(|k| k.eq_ignore_ascii_case(&name));
            c.tree(&p, Path::new(&name), !keep)?;
        } else {
            let keep = KEEP_FILES.iter().any(|k| k.eq_ignore_ascii_case(&name));
            c.file(&p, Path::new(&name), !keep)?;
        }
    }

    let mut m = BTreeMap::new();
    m.insert("tag".to_string(), new_tag.to_string());
    m.insert("sha256".to_string(), sha.to_string());
    m.insert("layer".to_string(), l.key().to_string());
    write_ini(&installed_file(root), &m)?;
    Ok(c.backed_up)
}

fn is_zip(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip"))
}

fn crc32_file(p: &Path) -> Option<u32> {
    let mut file = fs::File::open(p).ok()?;
    let mut h = crc32fast::Hasher::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Some(h.finalize())
}

/// Checks the installed files against a downloaded (and hash-checked) FULL zip of the same
/// version and puts back only the ones that are missing or differ. The player's folders and
/// settings (cache, data, logs, options.ini, ...) are left alone. Returns (files checked, files fixed).
pub fn repair_from_zip(zip_path: &Path, root: &Path, mut progress: impl FnMut(usize, usize)) -> Res<(usize, Vec<String>)> {
    if !is_zip(zip_path) {
        // One exe: put it back if it differs.
        let l = layer();
        let to = l.exe(root);
        let same = fs::metadata(&to).is_ok_and(|m| fs::metadata(zip_path).is_ok_and(|z| z.len() == m.len())) && sha256_file(&to).ok() == sha256_file(zip_path).ok();
        progress(1, 1);
        if same {
            return Ok((1, Vec::new()));
        }
        fs::copy(zip_path, &to).map_err(|e| format!("{}: {e}", l.exe_rel()))?;
        return Ok((1, vec![l.exe_rel().to_string()]));
    }
    let file = fs::File::open(zip_path).map_err(err)?;
    let mut z = zip::ZipArchive::new(file).map_err(err)?;
    // The package's top folder: where bin\larp.exe (or vodka.exe) is.
    let l = layer();
    let mut base: Option<PathBuf> = None;
    for i in 0..z.len() {
        let e = z.by_index(i).map_err(err)?;
        let Some(p) = e.enclosed_name() else { continue };
        if let Some(b) = l.package_base(&p) {
            if base.as_ref().is_none_or(|x| b.as_os_str().len() < x.as_os_str().len()) {
                base = Some(b);
            }
        }
    }
    let base = base.ok_or_else(|| not_in_download(l))?;

    let mut todo = Vec::new();
    for i in 0..z.len() {
        let e = z.by_index(i).map_err(err)?;
        if e.is_dir() {
            continue;
        }
        let Some(rel) = e.enclosed_name().and_then(|p| p.strip_prefix(&base).ok().map(Path::to_path_buf)) else { continue };
        let parts: Vec<String> = rel.components().map(|c| c.as_os_str().to_string_lossy().to_string()).collect();
        let kept = match parts.as_slice() {
            [] => true,
            [only] => KEEP_FILES.iter().any(|k| k.eq_ignore_ascii_case(only)),
            [first, ..] => KEEP_DIRS.iter().any(|k| k.eq_ignore_ascii_case(first)),
        };
        if !kept {
            todo.push((i, rel));
        }
    }

    let total = todo.len();
    let mut fixed = Vec::new();
    for (k, (i, rel)) in todo.into_iter().enumerate() {
        let mut e = z.by_index(i).map_err(err)?;
        let to = root.join(&rel);
        let same = fs::metadata(&to).is_ok_and(|m| m.len() == e.size()) && crc32_file(&to) == Some(e.crc32());
        if !same {
            if let Ok(meta) = fs::metadata(&to) {
                let mut perm = meta.permissions();
                #[allow(clippy::permissions_set_readonly_false)]
                perm.set_readonly(false);
                let _ = fs::set_permissions(&to, perm);
            }
            if let Some(parent) = to.parent() {
                fs::create_dir_all(parent).map_err(err)?;
            }
            let mut out = fs::File::create(&to).map_err(|x| format!("{}: {x}", rel.display()))?;
            std::io::copy(&mut e, &mut out).map_err(|x| format!("{}: {x}", rel.display()))?;
            fixed.push(rel.display().to_string());
        }
        progress(k + 1, total);
    }
    Ok((total, fixed))
}

pub struct BackupInfo {
    pub tag: String,
    pub replaced_by: String,
    larp_dir: String,
}

pub fn backup_info() -> Option<BackupInfo> {
    let br = backup_root();
    let m = read_ini(&br.join("backup.ini"));
    if m.is_empty() || !br.join("files").is_dir() {
        return None;
    }
    let g = |k: &str| m.get(k).cloned().unwrap_or_default();
    Some(BackupInfo { tag: g("tag"), replaced_by: g("replacedBy"), larp_dir: g("larpDir") })
}

pub fn restore_backup(root: &Path) -> Res<String> {
    let info = backup_info().ok_or("There is no backup.")?;
    let same = Path::new(info.larp_dir.trim_end_matches('\\')) == Path::new(root.display().to_string().trim_end_matches('\\'));
    if !same {
        return Err(format!("The backup is of another folder: {}", info.larp_dir));
    }
    let br = backup_root();
    if br.join("files").join(VODKA_SHADERS).is_dir() && root.join(VODKA_SHADERS).is_dir() {
        fs::remove_dir_all(root.join(VODKA_SHADERS)).map_err(|e| format!("{VODKA_SHADERS}: {e}"))?;
    }
    let mut c = Copier { root, backup: None, backed_up: 0 };
    c.tree(&br.join("files"), Path::new(""), true)?;
    let mut m = BTreeMap::new();
    m.insert("tag".to_string(), info.tag.clone());
    write_ini(&installed_file(root), &m)?;
    let _ = fs::remove_dir_all(&br);
    Ok(info.tag)
}

// ------------------------------------------------------------------ Hotwire's own updates

/// Where Hotwire's own releases are published. The repository must be public: Hotwire asks
/// GitHub without logging in.
pub const SELF_REPO: &str = "Videoscheat13/Hotwire";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

static ORIGINAL_EXE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// The path Hotwire was started from. Remembered at startup, because after a self-update the
/// running file has been renamed.
pub fn own_exe() -> PathBuf {
    ORIGINAL_EXE
        .get_or_init(|| std::env::current_exe().unwrap_or_else(|_| exe_dir().join("Hotwire.exe")))
        .clone()
}

fn stem_of(exe: &Path) -> String {
    exe.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "Hotwire".into())
}

/// Where the running exe goes during a self-update: `<stem>.old.exe`, or `<stem>.old-2.exe`
/// and so on when that name is held by an older copy that is still running.
fn aside_path(exe: &Path) -> PathBuf {
    let stem = stem_of(exe);
    for n in 1..100 {
        let name = if n == 1 { format!("{stem}.old.exe") } else { format!("{stem}.old-{n}.exe") };
        let p = exe.with_file_name(name);
        if !p.exists() || fs::remove_file(&p).is_ok() {
            return p;
        }
    }
    exe.with_file_name(format!("{stem}.old-{}.exe", std::process::id()))
}

/// Leftovers of earlier self-updates next to `exe`: old copies and an unfinished download.
fn leftovers(exe: &Path) -> Vec<PathBuf> {
    let stem = stem_of(exe).to_ascii_lowercase();
    let Some(dir) = exe.parent() else { return Vec::new() };
    let Ok(rd) = fs::read_dir(dir) else { return Vec::new() };
    rd.flatten()
        .map(|e| e.path())
        .filter(|p| {
            let n = p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
            n == format!("{stem}.new.exe") || (n.starts_with(&format!("{stem}.old")) && n.ends_with(".exe"))
        })
        .collect()
}

/// A build run from cargo's target folder never replaces itself.
pub fn is_dev_build() -> bool {
    let p = own_exe().display().to_string().to_ascii_lowercase();
    p.contains("\\target\\release\\") || p.contains("\\target\\debug\\")
}

/// Removes the previous exe a self-update left behind (it was still running then).
pub fn cleanup_old_self() {
    // Any copy still running stays locked and is tried again next time.
    for p in leftovers(&own_exe()) {
        let _ = fs::remove_file(p);
    }
}

pub fn parse_version(s: &str) -> Option<(u32, u32, u32)> {
    let s = s.trim();
    // Larp-AMD's tags: amd-4.6.1, and once v2026.12.06-amd-4.5.1.
    let s = s.find("amd-").map(|i| &s[i + 4..]).unwrap_or(s);
    let s = s.trim_start_matches(['v', 'V']);
    let core = s.split(['-', '+']).next()?;
    let mut it = core.split('.').map(|p| p.parse::<u32>().ok());
    Some((it.next()??, it.next().flatten().unwrap_or(0), it.next().flatten().unwrap_or(0)))
}

#[derive(Clone)]
pub struct SelfUpdate {
    pub version: String,
    pub url: String,
    pub size: u64,
    pub sha256: Option<String>,
}

/// The newest Hotwire release, if it is newer than this one.
pub fn check_self_update() -> Res<Option<SelfUpdate>> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(tls())
        .timeout_global(Some(Duration::from_secs(20)))
        .http_status_as_error(false)
        .build()
        .into();
    let mut resp = agent
        .get(format!("https://api.github.com/repos/{SELF_REPO}/releases/latest"))
        .header("User-Agent", UA)
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(err)?;
    match resp.status().as_u16() {
        200 => {}
        404 => return Err(format!("no public releases at {SELF_REPO} (is the repository private?)")),
        s => return Err(format!("GitHub answered {s}")),
    }
    let text = resp.body_mut().read_to_string().map_err(err)?;
    let r: Release = serde_json::from_str(&text).map_err(err)?;
    let (Some(latest), Some(mine)) = (parse_version(&r.tag_name), parse_version(VERSION)) else {
        return Err(format!("can't read the version {}", r.tag_name));
    };
    if latest <= mine {
        return Ok(None);
    }
    let asset = r
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case("Hotwire.exe"))
        .or_else(|| r.assets.iter().find(|a| a.name.to_ascii_lowercase().ends_with(".exe")))
        .ok_or_else(|| format!("release {} has no Hotwire.exe", r.tag_name))?;
    Ok(Some(SelfUpdate {
        version: r.tag_name.trim_start_matches(['v', 'V']).to_string(),
        url: asset.browser_download_url.clone(),
        size: asset.size,
        sha256: asset.digest.as_deref().and_then(|d| d.strip_prefix("sha256:")).map(|h| h.to_ascii_uppercase()),
    }))
}

/// Puts a downloaded, checked exe in place of the running one: the running file is renamed
/// (Windows allows that) and the new one takes its name. Takes effect at the next start.
pub fn swap_in_new_exe(new: &Path) -> Res<()> {
    swap_files(&own_exe(), new)
}

fn swap_files(exe: &Path, new: &Path) -> Res<()> {
    let old = aside_path(exe);
    fs::rename(exe, &old).map_err(|e| format!("couldn't move the running Hotwire.exe aside: {e}"))?;
    if let Err(e) = fs::rename(new, exe) {
        let _ = fs::rename(&old, exe);
        return Err(format!("couldn't put the new Hotwire.exe in place: {e}"));
    }
    Ok(())
}

/// Downloads the new Hotwire.exe next to the running one, checks it and swaps it in.
pub fn install_self_update(u: &SelfUpdate, progress: impl FnMut(u64, u64)) -> Res<()> {
    let new = own_exe().with_file_name(format!("{}.new.exe", stem_of(&own_exe())));
    let _ = fs::remove_file(&new);
    download(&u.url, &new, u.size, progress)?;
    let actual = sha256_file(&new)?;
    if let Some(expected) = &u.sha256 {
        if *expected != actual {
            let _ = fs::remove_file(&new);
            return Err("the download was damaged (SHA-256 mismatch); nothing was changed".into());
        }
    }
    if fs::metadata(&new).map(|m| m.len()).unwrap_or(0) < 100_000 {
        let _ = fs::remove_file(&new);
        return Err("the download is too small to be Hotwire.exe; nothing was changed".into());
    }
    swap_in_new_exe(&new)
}

/// Starts the (new) Hotwire.exe and ends this one.
pub fn restart_self() -> ! {
    let _ = Command::new(own_exe()).current_dir(exe_dir()).spawn();
    std::process::exit(0);
}

// ------------------------------------------------------------------ saves
//
// LARP keeps the game's saves in <Larp>\data\<title id>\saves (and the game's own settings in
// ...\storage). Extracting a new release into a new folder leaves them behind in the old one.

fn save_backup_root() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(exe_dir);
    base.join("Hotwire").join("save-backups")
}

pub fn save_backup_root_display() -> String {
    save_backup_root().display().to_string()
}

/// data\<title id> folders that hold a saves folder.
fn title_dirs(root: &Path) -> Vec<PathBuf> {
    let Ok(rd) = fs::read_dir(root.join("data")) else { return Vec::new() };
    rd.flatten().map(|e| e.path()).filter(|p| p.join("saves").is_dir()).collect()
}

fn walk_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk_files(&p, out);
        } else {
            out.push(p);
        }
    }
}

#[derive(Clone, Default)]
pub struct SaveSummary {
    pub files: usize,
    pub newest: Option<SystemTime>,
    pub dir: Option<PathBuf>,
}

pub fn saves_summary(root: &Path) -> SaveSummary {
    let mut s = SaveSummary::default();
    for t in title_dirs(root) {
        let mut files = Vec::new();
        walk_files(&t.join("saves"), &mut files);
        s.files += files.len();
        for f in files {
            if let Ok(m) = fs::metadata(&f).and_then(|m| m.modified()) {
                if s.newest.is_none_or(|n| m > n) {
                    s.newest = Some(m);
                }
            }
        }
        s.dir.get_or_insert(t.join("saves"));
    }
    s
}

fn same_dir(a: &Path, b: &Path) -> bool {
    let n = |p: &Path| p.display().to_string().trim_end_matches('\\').to_ascii_lowercase();
    n(a) == n(b)
}

/// The other Larp folder with the newest save, if that save is newer than the newest one in `current`.
pub fn newer_saves_elsewhere(current: &Path) -> Option<(PathBuf, SystemTime)> {
    let mine = saves_summary(current).newest;
    find_save_sources()
        .into_iter()
        .filter(|d| !same_dir(d, current))
        .filter_map(|d| saves_summary(&d).newest.map(|t| (d, t)))
        .filter(|(_, t)| mine.is_none_or(|m| *t > m))
        .max_by_key(|(_, t)| *t)
}

pub fn has_saves(root: &Path) -> bool {
    !title_dirs(root).is_empty()
}

/// Copies the saves (and the game's own settings in storage\) of another Larp folder into `to`.
/// Save files it replaces are backed up first; save slots only `to` has are kept; LARP's
/// settings.ini (the F10 menu) is left alone. Returns the number of files copied.
pub fn import_saves(from: &Path, to: &Path) -> Res<usize> {
    if same_dir(from, to) {
        return Err("That is the folder Hotwire already uses.".into());
    }
    let titles = title_dirs(from);
    if titles.is_empty() {
        return Err(format!("There are no saves in {}", from.display()));
    }
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let backup = save_backup_root().join(stamp.to_string());
    let mut copied = 0;
    for t in titles {
        let id = t.file_name().ok_or("bad save folder")?;
        let dest = to.join("data").join(id);
        let mut c = Copier { root: &dest, backup: Some(backup.join(id)), backed_up: 0 };
        for sub in ["saves", "storage"] {
            let src = t.join(sub);
            if src.is_dir() {
                let mut files = Vec::new();
                walk_files(&src, &mut files);
                copied += files.len();
                c.tree(&src, Path::new(sub), true)?;
            }
        }
    }
    // Keep the 5 newest save backups.
    if let Ok(rd) = fs::read_dir(save_backup_root()) {
        let mut all: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
        all.sort();
        while all.len() > 5 {
            let _ = fs::remove_dir_all(all.remove(0));
        }
    }
    Ok(copied)
}

// Copies of a runner's saves, made before each start and each update, to go back to.

const KEEP_COPIES: usize = 10;

pub fn save_copy_dir(l: Layer) -> PathBuf {
    app_dir().join("save-copies").join(l.key())
}

#[derive(serde::Serialize, Deserialize, Clone, Debug, Default)]
pub struct SaveCopy {
    /// Seconds since 1970.
    pub when: u64,
    /// "before playing", "before updating to v1.2"...
    pub why: String,
    pub files: usize,
    pub bytes: u64,
    /// Path, size and time of every file, to see whether anything changed since.
    list: Vec<String>,
    #[serde(skip)]
    pub dir: PathBuf,
}

/// A runner's save copies, newest first. A copy without its copy.json was never finished.
pub fn save_copies(l: Layer) -> Vec<SaveCopy> {
    let Ok(rd) = fs::read_dir(save_copy_dir(l)) else { return Vec::new() };
    let mut v: Vec<SaveCopy> = rd
        .flatten()
        .filter_map(|e| {
            let mut c: SaveCopy = serde_json::from_str(&fs::read_to_string(e.path().join("copy.json")).ok()?).ok()?;
            c.dir = e.path();
            Some(c)
        })
        .collect();
    v.sort_by(|a, b| b.dir.cmp(&a.dir));
    v
}

/// Copies the runner's saves (and the game's own settings). Ok(false): there are none, or
/// nothing changed since the newest copy.
pub fn copy_saves(l: Layer, root: &Path, why: &str) -> Res<bool> {
    let done = copy_saves_only(l, root, why)?;
    prune_save_copies(l);
    Ok(done)
}

fn prune_save_copies(l: Layer) {
    for c in save_copies(l).into_iter().skip(KEEP_COPIES) {
        let _ = fs::remove_dir_all(&c.dir);
    }
}

fn copy_saves_only(l: Layer, root: &Path, why: &str) -> Res<bool> {
    let data = root.join("data");
    let mut files = Vec::new();
    for t in title_dirs(root) {
        for sub in ["saves", "storage"] {
            walk_files(&t.join(sub), &mut files);
        }
    }
    if files.is_empty() {
        return Ok(false);
    }
    files.sort();
    let mut c = SaveCopy { why: why.into(), files: files.len(), when: secs(SystemTime::now()), ..Default::default() };
    for f in &files {
        let m = fs::metadata(f).map_err(err)?;
        c.bytes += m.len();
        let t = m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis());
        c.list.push(format!("{}|{}|{t}", f.strip_prefix(&data).unwrap_or(f).display(), m.len()));
    }
    if save_copies(l).first().is_some_and(|n| n.list == c.list) {
        return Ok(false);
    }
    // Milliseconds, so two copies within a second get a folder each.
    let ms = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let dir = save_copy_dir(l).join(format!("{ms:015}"));
    let copied = (|| -> Res<()> {
        for f in &files {
            let to = dir.join("data").join(f.strip_prefix(&data).map_err(|e| e.to_string())?);
            fs::create_dir_all(to.parent().ok_or("bad save folder")?).map_err(err)?;
            fs::copy(f, &to).map_err(|e| format!("{}: {e}", f.display()))?;
        }
        fs::write(dir.join("copy.json"), serde_json::to_string(&c).map_err(|e| e.to_string())?).map_err(err)
    })();
    if copied.is_err() {
        let _ = fs::remove_dir_all(&dir);
    }
    copied.map(|_| true)
}

/// Puts a copy back in place of the saves in `root`, which are copied first. If anything
/// fails, the saves that were there are put back.
pub fn restore_save_copy(l: Layer, root: &Path, copy: &SaveCopy) -> Res<()> {
    copy_saves_only(l, root, "before going back to an older copy")?;
    let mut moved: Vec<(PathBuf, Option<PathBuf>)> = Vec::new();
    let r = (|| -> Res<()> {
        for t in title_dirs(&copy.dir) {
            let id = t.file_name().ok_or("bad save folder")?;
            for sub in ["saves", "storage"] {
                let from = t.join(sub);
                if !from.is_dir() {
                    continue;
                }
                let to = root.join("data").join(id).join(sub);
                let aside = to.with_file_name(format!("{sub}.hotwire-old"));
                if to.exists() {
                    if aside.exists() {
                        fs::remove_dir_all(&aside).map_err(err)?;
                    }
                    fs::rename(&to, &aside).map_err(|e| format!("{}: {e}", to.display()))?;
                    moved.push((to.clone(), Some(aside)));
                } else {
                    moved.push((to.clone(), None));
                }
                Copier { root: &to, backup: None, backed_up: 0 }.tree(&from, Path::new(""), true)?;
            }
        }
        Ok(())
    })();
    for (to, aside) in moved {
        if r.is_err() {
            let _ = fs::remove_dir_all(&to);
            if let Some(a) = aside {
                let _ = fs::rename(a, &to);
            }
        } else if let Some(a) = aside {
            let _ = fs::remove_dir_all(a);
        }
    }
    prune_save_copies(l);
    r
}

pub fn secs(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// "just now", "5 min ago", "3 hours ago", "2 days ago".
pub fn ago(t: SystemTime) -> String {
    let s = SystemTime::now().duration_since(t).map(|d| d.as_secs()).unwrap_or(0);
    let plural = |n: u64, w: &str| format!("{n} {w}{} ago", if n == 1 { "" } else { "s" });
    match s {
        0..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", s / 60),
        3600..=86399 => plural(s / 3600, "hour"),
        _ => plural(s / 86400, "day"),
    }
}

// ------------------------------------------------------------------ tools

/// The parts of cache\ that the first start builds: the translated shaders and the pipelines.
const SHADER_DIRS: [&str; 2] = ["shaders", "pipelines"];

pub fn shader_cache_size(root: &Path) -> u64 {
    let mut files = Vec::new();
    for d in SHADER_DIRS {
        walk_files(&root.join("cache").join(d), &mut files);
    }
    files.iter().filter_map(|f| fs::metadata(f).ok()).map(|m| m.len()).sum()
}

/// Deletes the shader cache; the next start of LARP builds it again. Returns the bytes freed.
pub fn clear_shader_cache(root: &Path) -> Res<u64> {
    let size = shader_cache_size(root);
    for d in SHADER_DIRS {
        let p = root.join("cache").join(d);
        if p.exists() {
            fs::remove_dir_all(&p).map_err(|e| format!("cache\\{d}: {e}"))?;
        }
    }
    Ok(size)
}

fn settings_backup_root() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(exe_dir);
    base.join("Hotwire").join("settings-backups")
}

pub fn settings_backup_root_display() -> String {
    settings_backup_root().display().to_string()
}

/// Every setting of a LARP settings.ini set to `default` (which leaves the game's own value), with
/// its comments and sections kept.
fn defaults_text(s: &str) -> String {
    let nl = if s.contains("\r\n") { "\r\n" } else { "\n" };
    let mut out: Vec<String> = s
        .lines()
        .map(|line| {
            let t = line.trim_start();
            match line.split_once('=') {
                Some((k, _)) if !t.starts_with(';') && !t.starts_with('#') && !t.starts_with('[') => format!("{} = default", k.trim_end()),
                _ => line.to_string(),
            }
        })
        .collect();
    if s.ends_with('\n') {
        out.push(String::new());
    }
    out.join(nl)
}

/// Puts LARP's own settings (the F10 menu, data\<title id>\settings.ini) back to default, after
/// copying them to %LOCALAPPDATA%\Hotwire\settings-backups. Returns the number of files reset.
pub fn reset_larp_settings(root: &Path) -> Res<usize> {
    let Ok(rd) = fs::read_dir(root.join("data")) else { return Err(format!("There are no {} settings yet.", layer().name())) };
    let files: Vec<PathBuf> = rd.flatten().map(|e| e.path().join("settings.ini")).filter(|p| p.is_file()).collect();
    if files.is_empty() {
        return Err(format!("There are no {} settings yet: start the game once first.", layer().name()));
    }
    let backup = settings_backup_root().join(secs(SystemTime::now()).to_string());
    for f in &files {
        let id = f.parent().and_then(Path::file_name).ok_or("bad settings folder")?;
        fs::create_dir_all(backup.join(id)).map_err(err)?;
        fs::copy(f, backup.join(id).join("settings.ini")).map_err(err)?;
    }
    for f in &files {
        let s = fs::read_to_string(f).map_err(err)?;
        fs::write(f, defaults_text(&s)).map_err(err)?;
    }
    // Keep the 5 newest settings backups.
    if let Ok(rd) = fs::read_dir(settings_backup_root()) {
        let mut all: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
        all.sort();
        while all.len() > 5 {
            let _ = fs::remove_dir_all(all.remove(0));
        }
    }
    Ok(files.len())
}

/// The last `n` lines of logs\play.log.
pub fn play_log_tail(root: &Path, n: usize) -> Option<String> {
    let s = fs::read(root.join("logs").join("play.log")).ok()?;
    let s = String::from_utf8_lossy(&s);
    let lines: Vec<&str> = s.lines().collect();
    Some(lines[lines.len().saturating_sub(n)..].join("\n"))
}

/// Windows' version, as "Windows 11 ... (build 26100)".
pub fn windows_version() -> String {
    let out = hidden(Command::new("reg").args(["query", r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion"])).output();
    let text = out.map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
    let get = |k: &str| {
        text.lines().find_map(|l| {
            let mut it = l.split_whitespace();
            (it.next() == Some(k)).then(|| it.skip(1).collect::<Vec<_>>().join(" "))
        })
    };
    let build: u32 = get("CurrentBuildNumber").and_then(|b| b.parse().ok()).unwrap_or(0);
    // The registry still says "Windows 10" on Windows 11: builds 22000 and up are 11.
    let name = if build >= 22000 { "Windows 11".to_string() } else { "Windows 10".to_string() };
    let edition = get("DisplayVersion").unwrap_or_default();
    format!("{name} {edition} (build {build})").replace("  ", " ")
}

// ------------------------------------------------------------------ game folder + options.ini

pub fn game_dir(root: &Path) -> Option<PathBuf> {
    let s = fs::read_to_string(root.join("game-dir.txt")).ok()?;
    let line = s.trim_start_matches('\u{feff}').lines().next()?.trim().trim_matches('"').trim_end_matches('\\');
    let d = PathBuf::from(line);
    d.join(GAME_EXE).is_file().then_some(d)
}

pub fn save_game_dir(root: &Path, d: &Path) -> Res<()> {
    fs::create_dir_all(root).map_err(err)?;
    fs::write(root.join("game-dir.txt"), format!("{}\r\n", d.display())).map_err(err)
}

pub fn get_option(root: &Path, key: &str) -> Option<String> {
    let s = fs::read_to_string(root.join("options.ini")).ok()?;
    s.lines().find_map(|line| {
        let t = line.split([';', '#']).next().unwrap_or("");
        let (k, v) = t.split_once('=')?;
        (k.trim().eq_ignore_ascii_case(key) && !v.trim().is_empty()).then(|| v.trim().to_string())
    })
}

/// Changes one `key = value` line in options.ini and keeps everything else, comments included.
pub fn set_option(root: &Path, key: &str, value: &str) -> Res<()> {
    let path = root.join("options.ini");
    let s = fs::read_to_string(&path).unwrap_or_default();
    let mut lines: Vec<String> = s.lines().map(str::to_string).collect();
    let is_key = |l: &String| l.split_once('=').is_some_and(|(k, _)| k.trim().eq_ignore_ascii_case(key) && !k.trim_start().starts_with(';'));
    match lines.iter().position(is_key) {
        Some(i) => lines[i] = format!("{key} = {value}"),
        None => lines.push(format!("{key} = {value}")),
    }
    fs::write(&path, lines.join("\r\n") + "\r\n").map_err(err)
}

// ------------------------------------------------------------------ launch

/// Starts the game. Uses the package's own bin\launch.ps1 so it always matches the installed
/// version; older packages without it get larp.exe started directly.
/// Returns the running process and the log it writes.
pub fn start_game(root: &Path, game: &Path, series_s: bool, intro: bool) -> Res<(std::process::Child, PathBuf)> {
    match layer().kind() {
        Kind::Vodka => return start_vodka(root, game, series_s, intro),
        Kind::Own => return start_own(root, game),
        Kind::Larp => {}
    }
    let script = root.join("bin").join("launch.ps1");
    if script.is_file() {
        let mut cmd = Command::new("powershell.exe");
        cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"]).arg(&script);
        if series_s {
            cmd.arg("-SeriesS");
        }
        if intro {
            cmd.arg("-Intro");
        }
        let child = hidden(cmd.current_dir(root).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()))
            .spawn()
            .map_err(err)?;
        return Ok((child, root.join("logs").join("play.log")));
    }

    let logs = root.join("logs");
    fs::create_dir_all(&logs).map_err(err)?;
    let log = logs.join("play.log");
    let out = fs::File::create(&log).map_err(err)?;
    let errf = out.try_clone().map_err(err)?;
    let mut cmd = Command::new(root.join("bin").join("larp.exe"));
    cmd.arg("run").arg(game.join(GAME_EXE)).arg("--execute");
    if series_s {
        cmd.args(["--console", "series-s"]);
    }
    if !intro {
        cmd.args(["--", "-skipToIIS"]);
    }
    let fr = get_option(root, "frame_rate").unwrap_or_else(|| "60".into());
    cmd.env("LARP_CACHE_DIR", root.join("cache"))
        .env("LARP_DATA_DIR", root.join("data"))
        .env("LARP_DLSS_PATH", root.join("bin").join("dlss"))
        .env("LARP_FSR_PATH", root.join("bin").join("fsr"))
        .env("LARP_FRAME_RATE", fr)
        .env("LARP_DS_TRIGGERS", "1")
        .env("LARP_PROMPTS", "auto");
    let child = hidden(cmd.current_dir(root).stdout(out).stderr(errf)).spawn().map_err(err)?;
    Ok((child, log))
}

/// Opens a runner's own launcher (ReVIctory: victory.exe without arguments) or start script
/// (VIctory Bogdy: PLAY.cmd with the game folder, in a console window, as its README says).
/// Hotwire waits for it to close. Returns the process and a log, if the runner writes one Hotwire knows.
fn start_own(root: &Path, game: &Path) -> Res<(std::process::Child, PathBuf)> {
    let l = layer();
    match l {
        Layer::Bogdy => {
            let script = root.join("PLAY.cmd");
            if !script.is_file() {
                return Err("PLAY.cmd is missing from the VIctory Bogdy folder. Use Repair in Settings.".into());
            }
            // PLAY.cmd keeps the game folder in game-folder.txt (and asks for it when it is missing);
            // its PowerShell script also reads VICTORY_GAME_DIR. It offers to install PowerShell 7 itself.
            if game.join(GAME_EXE).is_file() {
                fs::write(root.join("game-folder.txt"), game.display().to_string()).map_err(err)?;
            }
            const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
            let child = Command::new("cmd.exe")
                .arg("/c")
                .arg(&script)
                .env("VICTORY_GAME_DIR", game)
                .current_dir(root)
                .creation_flags(CREATE_NEW_CONSOLE)
                .spawn()
                .map_err(err)?;
            Ok((child, logs_dir(l, root).join("play.log")))
        }
        _ => {
            let exe = l.exe(root);
            let child = Command::new(&exe).current_dir(root).spawn().map_err(|e| format!("{}: {e}", l.exe_rel()))?;
            Ok((child, logs_dir(l, root).join("play.log")))
        }
    }
}

/// PowerShell 7 (pwsh.exe) is on the PATH.
pub fn pwsh_installed() -> bool {
    hidden(Command::new("where.exe").arg("pwsh")).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
}

/// Starts vodka.exe the way VODKA's own launcher does, with its defaults: the runtimes beside
/// vodka.exe, and the cache, saves and logs in the VODKA folder.
fn start_vodka(root: &Path, game: &Path, series_s: bool, intro: bool) -> Res<(std::process::Child, PathBuf)> {
    let exe = Layer::Vodka.exe(root);
    let shaders = root.join(VODKA_SHADERS);
    if !shaders.is_dir() {
        return Err(format!("{VODKA_SHADERS} is missing from the VODKA folder. Use Repair VODKA files in Settings."));
    }
    let data = root.join("data");
    fs::create_dir_all(data.join("7952987A")).map_err(err)?;
    let cache = root.join("cache");
    fs::create_dir_all(&cache).map_err(err)?;
    let logs = root.join("logs");
    fs::create_dir_all(&logs).map_err(err)?;
    let log = logs.join("play.log");
    let out = fs::File::create(&log).map_err(err)?;
    let errf = out.try_clone().map_err(err)?;

    let fr = get_option(root, "frame_rate").unwrap_or_else(|| "60".into());
    let mut cmd = Command::new(&exe);
    cmd.env("LARP_LOG", "info")
        .env("NO_COLOR", "1")
        .env("LARP_GAME_DIR", game)
        .env("LARP_CACHE_DIR", &cache)
        .env("LARP_DATA_DIR", &data)
        .env("LARP_SHADER_REPLACE", &shaders)
        .env("LARP_DLSS_PATH", root.join("dlss"))
        .env("LARP_FSR_PATH", root.join("fsr"))
        .env("LARP_XESS_PATH", root.join("xess"))
        .env("LARP_FRAME_RATE", fr)
        .env("LARP_RT", "hardware")
        .env("LARP_SUBRENDER_WORKERS", "8")
        .env("LARP_LAZY_PIPELINES", "0")
        .env("LARP_PERF_OVERLAY", "0")
        .env("LARP_ULTRAWIDE", "0");
    let streamline = root.join("streamline");
    if streamline.join("sl.interposer.dll").is_file() {
        cmd.env("LARP_STREAMLINE_DIR", &streamline);
        // DLSS frame generation on RTX 20/30/40, as VODKA's launcher does by default.
        let mfg = root.join("mfg").join("MFGUnlocker.dll");
        if mfg.is_file() {
            cmd.env("LARP_MFG_UNLOCKER", &mfg);
            mark_mfg_menu_seen(&root.join("RTX40MFG-UI.ini"));
        }
    }
    let bindings = game.join("bindings.ini");
    if bindings.is_file() {
        cmd.env("LARP_MNK_BINDINGS", bindings);
    }
    cmd.arg("run")
        .arg(game.join(GAME_EXE))
        .arg("--execute")
        .args(["--console", if series_s { "series-s" } else { "series-x" }])
        .arg("--");
    if !intro {
        cmd.arg("-skipToIIS");
    }
    let child = hidden(cmd.current_dir(root).stdin(Stdio::null()).stdout(out).stderr(errf)).spawn().map_err(err)?;
    Ok((child, log))
}

/// `[Overlay] FirstLaunchMenuShown=1` in the MFG Unlocker's settings, so its menu doesn't open
/// over the game on the first start (it still opens with its hotkey).
fn mark_mfg_menu_seen(ini: &Path) {
    let text = fs::read_to_string(ini).unwrap_or_default();
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let mut section = String::new();
    let mut overlay_end = None;
    for (i, line) in lines.iter_mut().enumerate() {
        let t = line.trim().to_string();
        if t.starts_with('[') {
            section = t.to_ascii_lowercase();
            continue;
        }
        if section == "[overlay]" {
            overlay_end = Some(i + 1);
            if let Some((k, v)) = t.split_once('=') {
                if k.trim().eq_ignore_ascii_case("FirstLaunchMenuShown") {
                    if v.trim() == "1" {
                        return;
                    }
                    *line = "FirstLaunchMenuShown=1".into();
                    let _ = fs::write(ini, lines.join("\r\n") + "\r\n");
                    return;
                }
            }
        }
    }
    let header = lines.iter().position(|l| l.trim().eq_ignore_ascii_case("[overlay]"));
    match overlay_end.or(header.map(|i| i + 1)) {
        Some(at) => lines.insert(at, "FirstLaunchMenuShown=1".into()),
        None => {
            if lines.last().is_some_and(|l| !l.trim().is_empty()) {
                lines.push(String::new());
            }
            lines.push("[Overlay]".into());
            lines.push("FirstLaunchMenuShown=1".into());
        }
    }
    let _ = fs::write(ini, lines.join("\r\n") + "\r\n");
}

/// Runs `vodka.exe nvprofile`, which registers the NVIDIA driver profile VODKA needs. Exit codes:
/// 0 done, 3 nothing to change, 2 needs administrator permission.
pub fn vodka_nvprofile(root: &Path) -> Res<i32> {
    let st = hidden(Command::new(Layer::Vodka.exe(root)).arg("nvprofile").current_dir(root).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()))
        .status()
        .map_err(err)?;
    Ok(st.code().unwrap_or(-1))
}

fn run_elevated(exe: &Path, dir: &Path, args: &[&str]) -> Res<i32> {
    let q = |s: &str| s.replace('\'', "''");
    let list = args.iter().map(|a| format!("'{}'", q(a))).collect::<Vec<_>>().join(",");
    let ps = format!(
        "try {{ $p = Start-Process -FilePath '{}' -WorkingDirectory '{}' -ArgumentList {list} -Verb RunAs -Wait -PassThru -WindowStyle Hidden; exit $p.ExitCode }} catch {{ exit 1223 }}",
        q(&exe.display().to_string()),
        q(&dir.display().to_string())
    );
    let st = hidden(Command::new("powershell.exe").args(["-NoProfile", "-Command", &ps])).status().map_err(err)?;
    Ok(st.code().unwrap_or(-1))
}

/// The NVIDIA driver profile with a bigger shader heap, as administrator (Windows asks).
/// LARP: `larp.exe nv-profile --mb <mb>`; VODKA: `vodka.exe nvprofile` (it picks the size).
/// Returns the exit code (0 or 3 is fine, 1223 is cancelled).
pub fn nvidia_heap_fix(root: &Path, mb: u32) -> Res<i32> {
    match layer() {
        Layer::Larp | Layer::LarpAmd => run_elevated(&Layer::Larp.exe(root), root, &["nv-profile", "--mb", &mb.to_string()]),
        Layer::Vodka => run_elevated(&Layer::Vodka.exe(root), root, &["nvprofile"]),
        l => Err(format!("{} sets this up in its own launcher.", l.name())),
    }
}

fn local_appdata() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_default()
}

/// Where a runner with its own launcher keeps its saves and settings.
pub fn own_data_dir(l: Layer) -> PathBuf {
    match l {
        Layer::Bogdy => local_appdata().join("VIctoryBogdy").join("data"),
        _ => local_appdata().join("revictory"),
    }
}

/// The runner's log folder.
pub fn logs_dir(l: Layer, root: &Path) -> PathBuf {
    match l {
        Layer::Bogdy => local_appdata().join("VIctoryBogdy").join("logs"),
        Layer::ReVictory => local_appdata().join("revictory"),
        _ => root.join("logs"),
    }
}

#[derive(Clone, Debug)]
pub struct Mod {
    /// The file name as it is now, with .off if turned off.
    pub file: String,
    /// The name without .off.
    pub name: String,
    pub size: u64,
    pub on: bool,
}

/// The .dll and .asi files in a mods folder; turned-off ones end in .off.
pub fn list_mods(dir: &Path) -> Vec<Mod> {
    let mut out: Vec<Mod> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| {
            let file = e.file_name().to_string_lossy().to_string();
            let lower = file.to_ascii_lowercase();
            let (name, on) = match lower.strip_suffix(".off") {
                Some(_) => (file[..file.len() - 4].to_string(), false),
                None => (file.clone(), true),
            };
            let n = name.to_ascii_lowercase();
            (n.ends_with(".dll") || n.ends_with(".asi")).then(|| Mod { size: e.metadata().map(|m| m.len()).unwrap_or(0), file, name, on })
        })
        .collect();
    out.sort_by_key(|m| m.name.to_ascii_lowercase());
    out
}

/// Turns a mod off (adds .off) or back on.
pub fn toggle_mod(dir: &Path, m: &Mod) -> Res<()> {
    let to = if m.on { format!("{}.off", m.name) } else { m.name.clone() };
    if dir.join(&to).exists() {
        return Err(format!("{to} is already there"));
    }
    fs::rename(dir.join(&m.file), dir.join(&to)).map_err(err)
}

/// A desktop shortcut that starts this Hotwire with `args`. Returns its path.
pub fn create_shortcut(name: &str, args: &str) -> Res<PathBuf> {
    let exe = std::env::current_exe().map_err(err)?;
    let clean: String = name.chars().filter(|c| !r#"\/:*?"<>|"#.contains(*c)).collect();
    let desk = hidden(Command::new("powershell.exe").args(["-NoProfile", "-Command", "[Environment]::GetFolderPath('Desktop')"]))
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .ok_or("Couldn't find the desktop folder")?;
    let lnk = desk.join(format!("{clean}.lnk"));
    let q = |s: &str| s.replace('\'', "''");
    let script = format!(
        "$s=(New-Object -ComObject WScript.Shell).CreateShortcut('{}');$s.TargetPath='{}';$s.Arguments='{}';$s.WorkingDirectory='{}';$s.IconLocation='{},0';$s.Save()",
        q(&lnk.display().to_string()),
        q(&exe.display().to_string()),
        q(args),
        q(&exe.parent().unwrap_or(Path::new(".")).display().to_string()),
        q(&exe.display().to_string()),
    );
    let st = hidden(Command::new("powershell.exe").args(["-NoProfile", "-Command", &script])).status().map_err(err)?;
    if !st.success() || !lnk.is_file() {
        return Err("PowerShell couldn't write the shortcut".into());
    }
    Ok(lnk)
}

pub fn open_path(p: &Path) {
    let _ = fs::create_dir_all(p);
    let _ = Command::new("explorer.exe").arg(p).spawn();
}

pub fn open_file(p: &Path) {
    let _ = Command::new("notepad.exe").arg(p).spawn();
}

pub fn open_url(url: &str) {
    let _ = Command::new("explorer.exe").arg(url).spawn();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_in_paths() {
        assert_eq!(version_in_path(Path::new(r"C:\x\larp-v1.2.3-windows-FULL\Larp")).as_deref(), Some("v1.2.3"));
        assert_eq!(version_in_path(Path::new(r"C:\x\larp-v1.2.3-amd.2-windows-amd-FULL\Larp")).as_deref(), Some("v1.2.3-amd.2"));
        assert_eq!(version_in_path(Path::new(r"C:\Users\vince\Larp")), None);
    }

    #[test]
    fn versions_compare() {
        assert_eq!(parse_version("v1.2.3"), Some((1, 2, 3)));
        assert_eq!(parse_version("1.10"), Some((1, 10, 0)));
        assert_eq!(parse_version("v2.0.0-beta.1"), Some((2, 0, 0)));
        assert!(parse_version("v1.10.0") > parse_version("v1.9.9"));
        assert_eq!(parse_version("latest"), None);
    }

    #[test]
    fn self_swap() {
        let t = std::env::temp_dir().join(format!("hotwire-swap-{}", std::process::id()));
        let _ = fs::remove_dir_all(&t);
        fs::create_dir_all(&t).unwrap();
        let (exe, old, new) = (t.join("Hotwire.exe"), t.join("Hotwire.old.exe"), t.join("Hotwire.new.exe"));
        fs::write(&exe, "v1").unwrap();
        fs::write(&old, "stale").unwrap();
        fs::write(&new, "v2").unwrap();
        swap_files(&exe, &new).unwrap();
        assert_eq!(fs::read_to_string(&exe).unwrap(), "v2");
        assert_eq!(fs::read_to_string(&old).unwrap(), "v1");
        assert!(!new.exists());
        // A missing new file puts the old exe back.
        assert!(swap_files(&exe, &t.join("missing.exe")).is_err());
        assert_eq!(fs::read_to_string(&exe).unwrap(), "v2");
        // Hotwire.old.exe can't be removed (here a folder stands in for a copy that is still
        // running): the running exe goes to Hotwire.old-2.exe instead.
        assert!(!old.exists());
        fs::create_dir(&old).unwrap();
        fs::write(old.join("x"), "").unwrap();
        fs::write(&new, "v3").unwrap();
        swap_files(&exe, &new).unwrap();
        assert_eq!(fs::read_to_string(&exe).unwrap(), "v3");
        assert_eq!(fs::read_to_string(t.join("Hotwire.old-2.exe")).unwrap(), "v2");
        fs::write(&new, "partial").unwrap();
        let mut left = leftovers(&exe);
        left.sort();
        assert_eq!(left, vec![t.join("Hotwire.new.exe"), t.join("Hotwire.old-2.exe"), old.clone()]);
        let _ = fs::remove_dir_all(&t);
    }

    #[test]
    fn notes_tables() {
        let l = notes_lines("| Zone | V2.0 |\n| --- | :---: |\n| Light | 27.6 |");
        let texts: Vec<&str> = l.iter().map(|(s, _)| s.as_str()).collect();
        assert_eq!(texts, ["Zone  ·  V2.0", "Light  ·  27.6"]);
    }

    #[test]
    fn notes_cleanup() {
        let n = notes_lines("## LARP `v1` **bold** [link](http://x)\n\n- item\n### Thank you\nnames");
        assert_eq!(n[0], ("LARP v1 bold link".to_string(), true));
        assert_eq!(n[2].0, "•  item");
        assert_eq!(n.len(), 3);
    }

    #[test]
    fn channel_match() {
        assert!(CHANNELS[0].matches("larp-v1.2.3-windows-FULL.zip"));
        assert!(!CHANNELS[0].matches("larp-v1.2.3-windows-amd-FULL.zip"));
        assert!(!CHANNELS[0].matches("larp-v1.2.3-windows-UPDATE.zip"));
        assert!(!channel("nvidia-test").matches("larp-v1.2.6-linux-rc.2-linux-FULL.zip"));
        assert!(channel("amd").matches("larp-v1.2.3-amd.2-windows-amd-FULL.zip"));
        let ch = |l: Layer| channel_for(l, "nvidia");
        assert!(ch(Layer::Vodka).matches("vodka-win64.zip"));
        assert!(!ch(Layer::Vodka).matches("VODKA-Setup.exe"));
        assert!(!ch(Layer::Vodka).matches("SHA256SUMS.txt"));
        assert!(!CHANNELS[0].matches("vodka-win64.zip"));
        assert!(ch(Layer::LarpAmd).matches("larp-amd-4.6.1.zip"));
        assert!(ch(Layer::LarpAmd).matches("larp-amd-fix-4.5.1.zip"));
        assert!(!ch(Layer::LarpAmd).matches("larp.exe"));
        assert!(!CHANNELS[2].matches("larp-amd-4.6.1.zip"));
        assert!(ch(Layer::ReVictory).matches("victory.exe"));
        assert!(!ch(Layer::ReVictory).matches("victory.pdb"));
        assert!(ch(Layer::Bogdy).matches("victory-bogdy-v2.1.0-windows-x64-x86-64-v3.zip"));
        assert!(!ch(Layer::Bogdy).matches("victory-amd.exe"));
        assert!(!ch(Layer::Bogdy).matches("SHA256SUMS.txt"));
        assert_eq!(ch(Layer::Larp).key, "nvidia");
        for l in LAYERS {
            assert_eq!(Layer::from_key(l.key()), l);
        }
        assert_eq!(parse_version("amd-4.6.1"), Some((4, 6, 1)));
        assert_eq!(parse_version("v2026.12.06-amd-4.5.1"), Some((4, 5, 1)));
        assert_eq!(parse_version("v1.3.1-rc.4"), Some((1, 3, 1)));
    }

    #[test]
    fn vodka_layout() {
        let v = Layer::Vodka;
        assert_eq!(v.package_base(Path::new("vodka-win64/vodka.exe")), Some(PathBuf::from("vodka-win64")));
        assert_eq!(v.package_base(Path::new("vodka.exe")), Some(PathBuf::new()));
        assert_eq!(v.package_base(Path::new("vodka-win64/vodka-launcher.exe")), None);
        assert_eq!(Layer::Larp.package_base(Path::new("Larp/bin/larp.exe")), Some(PathBuf::from("Larp")));
        assert_eq!(Layer::Larp.package_base(Path::new("vodka.exe")), None);
        assert_eq!(Layer::LarpAmd.package_base(Path::new("bin/larp.exe")), Some(PathBuf::new()));
        assert_eq!(Layer::ReVictory.package_base(Path::new("victory.exe")), Some(PathBuf::new()));
        assert_eq!(Layer::Bogdy.package_base(Path::new("victory-amd.exe")), Some(PathBuf::new()));
        assert_eq!(Layer::Bogdy.package_base(Path::new("scripts/PLAY_AMD.ps1")), None);
        assert_eq!(Layer::Bogdy.dll_dir(Path::new("B"), "fsr"), PathBuf::from("B").join("fsr"));
        assert_eq!(v.dll_dir(Path::new("V"), "dlss"), PathBuf::from("V").join("dlss"));
        assert_eq!(Layer::from_key("VODKA"), v);
        assert_eq!(Layer::from_key(""), Layer::Larp);

        let d = std::env::temp_dir().join(format!("hotwire-vodka-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        assert!(!is_folder(v, &d));
        fs::write(d.join("vodka.exe"), "x").unwrap();
        assert!(is_folder(v, &d) && !is_folder(Layer::Larp, &d));
        // LARP and Larp-AMD share a layout: BUILD.txt or Hotwire's own note tells them apart.
        fs::create_dir_all(d.join("bin")).unwrap();
        fs::write(d.join("bin").join("larp.exe"), "x").unwrap();
        assert!(is_folder(Layer::Larp, &d) && !is_folder(Layer::LarpAmd, &d));
        fs::write(d.join("BUILD.txt"), "larp.exe built from github.com/iceboerg00/larp-amd, tag amd-4.6.1, commit 42f2cf5").unwrap();
        assert!(is_folder(Layer::LarpAmd, &d) && !is_folder(Layer::Larp, &d));
        fs::write(installed_file(&d), "tag=v1.3.1\r\nlayer=larp\r\n").unwrap();
        assert!(is_folder(Layer::Larp, &d) && !is_folder(Layer::LarpAmd, &d));

        let ini = d.join("RTX40MFG-UI.ini");
        mark_mfg_menu_seen(&ini);
        assert_eq!(fs::read_to_string(&ini).unwrap(), "[Overlay]\r\nFirstLaunchMenuShown=1\r\n");
        fs::write(&ini, "[Overlay]\r\nHotkey=F7\r\nFirstLaunchMenuShown=0\r\n[Other]\r\na=1\r\n").unwrap();
        mark_mfg_menu_seen(&ini);
        assert_eq!(fs::read_to_string(&ini).unwrap(), "[Overlay]\r\nHotkey=F7\r\nFirstLaunchMenuShown=1\r\n[Other]\r\na=1\r\n");
        let _ = fs::remove_dir_all(&d);
    }

    fn rel(tag: &str, pre: bool, date: &str, asset: &str) -> Release {
        Release {
            tag_name: tag.into(),
            body: None,
            draft: false,
            prerelease: pre,
            published_at: Some(date.into()),
            assets: vec![Asset { name: asset.into(), browser_download_url: String::new(), size: 1, digest: None }],
        }
    }

    #[test]
    fn vodka_test_builds() {
        let list = vec![rel("v0.9.0-rc.4", true, "2026-12-21", "vodka-win64.zip"), rel("v0.8.1", false, "2026-12-19", "vodka-win64.zip")];
        let stable = OTHER_CHANNELS.iter().find(|c| c.layer == Layer::Vodka).unwrap();
        let test = OTHER_TEST_CHANNELS.iter().find(|c| c.layer == Layer::Vodka).unwrap();
        assert_eq!(find_latest(&list, stable).unwrap().release.tag_name, "v0.8.1");
        assert_eq!(find_latest(&list, test).unwrap().release.tag_name, "v0.9.0-rc.4");
        // Back on stable with the test build installed: it's kept until stable catches up.
        assert!(parse_version("v0.9.0-rc.4") > parse_version("v0.8.1"));
    }

    #[test]
    fn channels_pick_the_right_release() {
        // The releases page as it was on 2026-12-08, newest first.
        let list = vec![
            rel("v1.2.6-rc.2", true, "2026-12-08T16", "larp-v1.2.6-rc.2-windows-FULL.zip"),
            rel("v1.2.6-linux-rc.2", true, "2026-12-08T15", "larp-v1.2.6-linux-rc.2-linux-FULL.zip"),
            rel("v1.2.5", true, "2026-12-08T01", "larp-v1.2.5-windows-FULL.zip"),
            rel("v1.2.4-amd", true, "2026-12-07T17:31:23", "larp-v1.2.4-amd-windows-amd-FULL.zip"),
            rel("v1.2.4", false, "2026-12-07T17:31:00", "larp-v1.2.4-windows-FULL.zip"),
            rel("v1.2.3-amd-rc.1", true, "2026-12-07T10", "larp-v1.2.3-amd-rc.1-windows-amd-FULL.zip"),
            rel("v1.2.1", false, "2026-12-07T01", "larp-v1.2.1-windows-amd-FULL.zip"),
        ];
        let pick = |key: &str| find_latest(&list, channel(key)).map(|f| f.release.tag_name);
        assert_eq!(pick("nvidia").as_deref(), Some("v1.2.4"));
        assert_eq!(pick("nvidia-test").as_deref(), Some("v1.2.6-rc.2"));
        assert_eq!(pick("amd").as_deref(), Some("v1.2.4-amd"));
        assert_eq!(pick("amd-test").as_deref(), Some("v1.2.4-amd"));
        assert!(list[5].is_test());
        assert!(!rel("v1.2.3-amd.2", true, "", "").is_test());
    }

    /// Tests that point LOCALAPPDATA somewhere else take turns.
    static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn import_saves_backs_up_and_merges() {
        let _g = ENV_LOCK.lock().unwrap();
        let t = std::env::temp_dir().join(format!("hotwire-saves-{}", std::process::id()));
        let _ = fs::remove_dir_all(&t);
        // SAFETY: tests that touch LOCALAPPDATA hold ENV_LOCK.
        unsafe { std::env::set_var("LOCALAPPDATA", t.join("lad")) };
        let old = t.join("old").join("Larp");
        let new = t.join("new").join("Larp");
        let w = |p: PathBuf, s: &str| {
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, s).unwrap();
        };
        w(old.join("data/7952987A/saves/slot/SARC0015/0"), "old-folder save");
        w(old.join("data/7952987A/storage/settings/settings.xml"), "game settings");
        w(old.join("data/7952987A/settings.ini"), "old F10");
        w(new.join("data/7952987A/saves/slot/SARC0015/0"), "fresh start");
        w(new.join("data/7952987A/saves/slot/SARC0016/0"), "only in new");
        w(new.join("data/7952987A/settings.ini"), "new F10");

        assert!(has_saves(&old) && saves_summary(&old).files == 1);
        let n = import_saves(&old, &new).unwrap();
        assert_eq!(n, 2);
        let r = |p: &str| fs::read_to_string(new.join(p)).unwrap();
        assert_eq!(r("data/7952987A/saves/slot/SARC0015/0"), "old-folder save");
        assert_eq!(r("data/7952987A/saves/slot/SARC0016/0"), "only in new");
        assert_eq!(r("data/7952987A/storage/settings/settings.xml"), "game settings");
        assert_eq!(r("data/7952987A/settings.ini"), "new F10");
        let mut backed = Vec::new();
        walk_files(&save_backup_root(), &mut backed);
        assert_eq!(backed.len(), 1);
        assert_eq!(fs::read_to_string(&backed[0]).unwrap(), "fresh start");
        assert!(import_saves(&new, &new).is_err());
        let _ = fs::remove_dir_all(&t);
    }

    #[test]
    fn save_copies_and_going_back() {
        let _g = ENV_LOCK.lock().unwrap();
        let t = std::env::temp_dir().join(format!("hotwire-copies-{}", std::process::id()));
        let _ = fs::remove_dir_all(&t);
        // SAFETY: tests that touch LOCALAPPDATA hold ENV_LOCK.
        unsafe { std::env::set_var("LOCALAPPDATA", t.join("lad")) };
        let root = t.join("VODKA");
        let l = Layer::Vodka;
        let w = |p: &str, s: &str| {
            let p = root.join("data/7952987A").join(p);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, s).unwrap();
        };
        let r = |p: &str| fs::read_to_string(root.join("data/7952987A").join(p)).ok();
        assert!(!copy_saves(l, &root, "x").unwrap());
        w("saves/slot1", "one");
        w("storage/s.xml", "set");
        w("settings.ini", "F10");
        assert!(copy_saves(l, &root, "before playing").unwrap());
        // Nothing changed: no second copy.
        assert!(!copy_saves(l, &root, "before playing").unwrap());
        w("saves/slot1", "later");
        w("saves/slot2", "new");
        w("settings.ini", "F10 later");
        let first = save_copies(l).remove(0);
        assert_eq!((first.files, first.bytes), (2, 6));
        restore_save_copy(l, &root, &first).unwrap();
        assert_eq!(r("saves/slot1").as_deref(), Some("one"));
        assert_eq!(r("saves/slot2"), None);
        assert_eq!(r("settings.ini").as_deref(), Some("F10 later"));
        assert!(!root.join("data/7952987A/saves.hotwire-old").exists());
        // What was there before going back can be put back too.
        let all = save_copies(l);
        assert_eq!(all.len(), 2);
        restore_save_copy(l, &root, &all[0]).unwrap();
        assert_eq!(r("saves/slot2").as_deref(), Some("new"));
        for n in 0..KEEP_COPIES + 3 {
            w("saves/slot1", &"x".repeat(n + 10));
            assert!(copy_saves(l, &root, "before playing").unwrap());
            std::thread::sleep(std::time::Duration::from_millis(3));
        }
        assert_eq!(save_copies(l).len(), KEEP_COPIES);
        let _ = fs::remove_dir_all(&t);
    }

    #[test]
    fn install_backup_restore() {
        let _g = ENV_LOCK.lock().unwrap();
        let t = std::env::temp_dir().join(format!("hotwire-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&t);
        // SAFETY: tests that touch LOCALAPPDATA hold ENV_LOCK.
        unsafe { std::env::set_var("LOCALAPPDATA", t.join("lad")) };
        let root = t.join("Larp");
        fs::create_dir_all(root.join("bin")).unwrap();
        fs::create_dir_all(root.join("cache")).unwrap();
        fs::write(root.join("bin/larp.exe"), "OLD").unwrap();
        fs::write(root.join("options.ini"), "; keep me\nframe_rate = 40\n").unwrap();
        fs::write(root.join("cache/c.bin"), "user").unwrap();

        // fake package: Larp/bin/larp.exe, options.ini, cache/c.bin, cache/new.bin
        let zp = t.join("dl").join("p.zip");
        fs::create_dir_all(zp.parent().unwrap()).unwrap();
        let mut z = zip::ZipWriter::new(fs::File::create(&zp).unwrap());
        let o = zip::write::SimpleFileOptions::default();
        for (n, c) in [("Larp/bin/larp.exe", "NEW"), ("Larp/options.ini", "frame_rate = 60"), ("Larp/cache/c.bin", "pkg"), ("Larp/cache/new.bin", "pkg")] {
            z.start_file(n, o).unwrap();
            z.write_all(c.as_bytes()).unwrap();
        }
        z.finish().unwrap();

        let n = install_from_zip(&zp, &root, "vNEW", "X", Some("vOLD")).unwrap();
        assert_eq!(n, 1, "only larp.exe is replaced, so only it is backed up");
        assert_eq!(fs::read_to_string(root.join("bin/larp.exe")).unwrap(), "NEW");
        assert_eq!(fs::read_to_string(root.join("cache/c.bin")).unwrap(), "user");
        assert_eq!(fs::read_to_string(root.join("cache/new.bin")).unwrap(), "pkg");
        assert_eq!(get_option(&root, "frame_rate").as_deref(), Some("40"));
        assert_eq!(installed_tag(&root).as_deref(), Some("vNEW"));

        set_option(&root, "frame_rate", "30").unwrap();
        let s = fs::read_to_string(root.join("options.ini")).unwrap();
        assert!(s.contains("; keep me") && s.contains("frame_rate = 30"));

        assert_eq!(restore_backup(&root).unwrap(), "vOLD");
        assert_eq!(fs::read_to_string(root.join("bin/larp.exe")).unwrap(), "OLD");
        assert_eq!(installed_tag(&root).as_deref(), Some("vOLD"));
        assert!(backup_info().is_none());
        let _ = fs::remove_dir_all(&t);
    }

    #[test]
    fn repair_puts_back_only_broken_files() {
        let t = std::env::temp_dir().join(format!("hotwire-repair-{}", std::process::id()));
        let _ = fs::remove_dir_all(&t);
        let root = t.join("Larp");
        fs::create_dir_all(root.join("bin")).unwrap();
        fs::create_dir_all(root.join("cache")).unwrap();
        fs::write(root.join("bin/larp.exe"), "EXE").unwrap();
        fs::write(root.join("bin/a.dll"), "BROKEN").unwrap(); // damaged
        // bin/b.dll missing
        fs::write(root.join("options.ini"), "mine").unwrap();
        fs::write(root.join("cache/c.bin"), "user").unwrap();

        let zp = t.join("p.zip");
        let mut z = zip::ZipWriter::new(fs::File::create(&zp).unwrap());
        let o = zip::write::SimpleFileOptions::default();
        for (n, c) in [("Larp/bin/larp.exe", "EXE"), ("Larp/bin/a.dll", "AAA"), ("Larp/bin/b.dll", "BBB"), ("Larp/options.ini", "pkg"), ("Larp/cache/c.bin", "pkg")] {
            z.start_file(n, o).unwrap();
            z.write_all(c.as_bytes()).unwrap();
        }
        z.finish().unwrap();

        let (checked, mut fixed) = repair_from_zip(&zp, &root, |_, _| {}).unwrap();
        fixed.sort();
        assert_eq!(checked, 3, "options.ini and cache are the player's");
        assert_eq!(fixed, vec![r"bin\a.dll".to_string(), r"bin\b.dll".to_string()]);
        assert_eq!(fs::read_to_string(root.join("bin/a.dll")).unwrap(), "AAA");
        assert_eq!(fs::read_to_string(root.join("options.ini")).unwrap(), "mine");
        assert_eq!(fs::read_to_string(root.join("cache/c.bin")).unwrap(), "user");
        assert!(repair_from_zip(&zp, &root, |_, _| {}).unwrap().1.is_empty());
        let _ = fs::remove_dir_all(&t);
    }

    /// Against a real package: HOTWIRE_ZIP=<FULL zip> HOTWIRE_ROOT=<copy of a Larp folder>.
    #[test]
    #[ignore]
    fn repair_real_package() {
        let zip = PathBuf::from(std::env::var("HOTWIRE_ZIP").unwrap());
        let root = PathBuf::from(std::env::var("HOTWIRE_ROOT").unwrap());
        let (checked, fixed) = repair_from_zip(&zip, &root, |_, _| {}).unwrap();
        println!("checked {checked}, fixed {}: {fixed:?}", fixed.len());
    }

    #[test]
    fn settings_reset_keeps_comments() {
        let s = "; comment = not a key\r\n[picture]\r\nlanguage = de\r\nframe_rate=60\r\n";
        assert_eq!(defaults_text(s), "; comment = not a key\r\n[picture]\r\nlanguage = default\r\nframe_rate = default\r\n");
    }

    #[test]
    fn dll_list_and_cache() {
        let _g = ENV_LOCK.lock().unwrap();
        let t = std::env::temp_dir().join(format!("hotwire-dll-{}", std::process::id()));
        let _ = fs::remove_dir_all(&t);
        let root = t.join("Larp");
        fs::create_dir_all(root.join("bin/dlss")).unwrap();
        fs::write(root.join("bin/dlss/NVNGX_DLSS.dll"), "x").unwrap();
        fs::write(root.join("bin/dlss/extra.dll"), "y").unwrap();
        let l = dlls(&root, "dlss");
        assert_eq!(l.len(), 4);
        assert_eq!(l[0].size, Some(1));
        assert!(l[1].size.is_none() && l[2].size.is_none());
        assert_eq!(l[3].name, "extra.dll");

        let pick = t.join("nvngx_dlssg.dll");
        fs::write(&pick, "fg").unwrap();
        assert!(add_dll(&root, "dlss", "nvngx_dlssd.dll", &pick).is_err(), "wrong name is refused");
        add_dll(&root, "dlss", "nvngx_dlssg.dll", &pick).unwrap();
        assert_eq!(dlls(&root, "dlss")[1].size, Some(2));

        fs::create_dir_all(root.join("cache/shaders/x")).unwrap();
        fs::create_dir_all(root.join("cache/dstorage")).unwrap();
        fs::write(root.join("cache/shaders/x/s.bin"), "1234").unwrap();
        fs::write(root.join("cache/dstorage/d.bin"), "keep").unwrap();
        assert_eq!(clear_shader_cache(&root).unwrap(), 4);
        assert!(!root.join("cache/shaders").exists() && root.join("cache/dstorage/d.bin").exists());

        // SAFETY: tests that touch LOCALAPPDATA hold ENV_LOCK.
        unsafe { std::env::set_var("LOCALAPPDATA", t.join("lad")) };
        assert!(reset_larp_settings(&root).is_err(), "no settings yet");
        fs::create_dir_all(root.join("data/7952987A")).unwrap();
        fs::write(root.join("data/7952987A/settings.ini"), "a = 1\n").unwrap();
        assert_eq!(reset_larp_settings(&root).unwrap(), 1);
        assert_eq!(fs::read_to_string(root.join("data/7952987A/settings.ini")).unwrap(), "a = default\n");
        let backups: Vec<_> = fs::read_dir(t.join("lad/Hotwire/settings-backups")).unwrap().flatten().collect();
        assert_eq!(fs::read_to_string(backups[0].path().join("7952987A/settings.ini")).unwrap(), "a = 1\n");
        let _ = fs::remove_dir_all(&t);
    }

    #[test]
    fn gone_runners() {
        // Only Bogdy's bit is touched here; LARP stays as it is.
        assert!(!is_checked(Layer::Bogdy) && !is_gone(Layer::Bogdy));
        mark_gone(Layer::Bogdy, true);
        assert!(is_checked(Layer::Bogdy) && is_gone(Layer::Bogdy) && !is_gone(Layer::Larp));
        assert!(gone_text(Layer::Bogdy).contains("github.com/ByBogdy/victory-bogdy"));
        mark_gone(Layer::Bogdy, false);
        assert!(is_checked(Layer::Bogdy) && !is_gone(Layer::Bogdy));
    }
}
