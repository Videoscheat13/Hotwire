#![windows_subsystem = "windows"]
//! Hotwire: an auto-updating launcher for LARP (https://github.com/larpcity/larp) and the runners
//! built on it or on VIctory: Larp-AMD, VODKA, ReVIctory and VIctory Bogdy.

mod catalog;
mod core;
mod dialog;
mod icon;
mod others;
mod played;
mod portwatch;
mod runtimes;

use crate::core as c;
use crate::others as ot;
use crate::portwatch as pw;
use crate::runtimes as rt;
use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, Margin, RichText, Stroke, Vec2};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

// ------------------------------------------------------------------ look

const BG: Color32 = Color32::from_rgb(13, 14, 17);
const CARD: Color32 = Color32::from_rgb(22, 23, 28);
const BORDER: Color32 = Color32::from_rgb(44, 46, 54);
const FG: Color32 = Color32::from_rgb(236, 237, 241);
/// Shown when hovering Install on a runner that isn't one of Hotwire's own.
const NOT_CHECKED: &str = "Hotwire knows its own five runners: how to install, update and start them. This one is from someone else. Hotwire only makes sure the download is the exact file on GitHub (its SHA-256) and starts its exe; it hasn't looked at what the runner does. Install only what you trust.";
const PLAYED_HOVER: &str = "Counted while the program Hotwire started is open. If that is a launcher which closes when the game starts, the time is too short.";
const DIM: Color32 = Color32::from_rgb(148, 150, 162);
const ACCENT: Color32 = Color32::from_rgb(240, 72, 150);
const ACCENT_HOVER: Color32 = Color32::from_rgb(255, 102, 170);
const GOOD: Color32 = Color32::from_rgb(120, 220, 120);
const WARN: Color32 = Color32::from_rgb(255, 184, 77);
const BAD: Color32 = Color32::from_rgb(255, 99, 99);
const BTN: Color32 = Color32::from_rgb(30, 31, 38);
const BTN_HOVER: Color32 = Color32::from_rgb(42, 44, 53);

fn semi(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semi".into()))
}
fn black(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("black".into()))
}
fn mono(size: f32) -> FontId {
    FontId::monospace(size)
}

fn setup_style(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let load = |f: &str| std::fs::read(format!(r"C:\Windows\Fonts\{f}")).ok();
    let add = |fonts: &mut egui::FontDefinitions, name: &str, file: &str| -> bool {
        match load(file) {
            Some(bytes) => {
                fonts.font_data.insert(name.into(), Arc::new(egui::FontData::from_owned(bytes)));
                true
            }
            None => false,
        }
    };
    let base_prop = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let base_mono = fonts.families.get(&FontFamily::Monospace).cloned().unwrap_or_default();
    let sym = add(&mut fonts, "symbols", "seguisym.ttf");
    let with = |first: Option<&str>, base: &Vec<String>| -> Vec<String> {
        let mut v: Vec<String> = first.map(|f| vec![f.to_string()]).unwrap_or_default();
        v.extend(base.iter().cloned());
        if sym {
            v.push("symbols".into());
        }
        v
    };
    let ui = add(&mut fonts, "segoe", "segoeui.ttf").then_some("segoe");
    let sb = add(&mut fonts, "segoe-semi", "seguisb.ttf").then_some("segoe-semi").or(ui);
    let bl = add(&mut fonts, "segoe-black", "seguibl.ttf").then_some("segoe-black").or(sb);
    let mo = add(&mut fonts, "consolas", "consola.ttf").then_some("consolas");
    fonts.families.insert(FontFamily::Proportional, with(ui, &base_prop));
    fonts.families.insert(FontFamily::Monospace, with(mo, &base_mono));
    fonts.families.insert(FontFamily::Name("semi".into()), with(sb, &base_prop));
    fonts.families.insert(FontFamily::Name("black".into()), with(bl, &base_prop));
    ctx.set_fonts(fonts);

    ctx.global_style_mut(|s| {
        let v = &mut s.visuals;
        *v = egui::Visuals::dark();
        v.panel_fill = BG;
        v.window_fill = CARD;
        v.extreme_bg_color = BTN;
        v.hyperlink_color = ACCENT;
        v.override_text_color = Some(FG);
        v.selection.bg_fill = ACCENT.gamma_multiply(0.6);
        for (w, fill) in [
            (&mut v.widgets.inactive, BTN),
            (&mut v.widgets.hovered, BTN_HOVER),
            (&mut v.widgets.active, BTN_HOVER),
            (&mut v.widgets.open, BTN_HOVER),
        ] {
            w.weak_bg_fill = fill;
            w.bg_fill = fill;
            w.bg_stroke = Stroke::new(1.0, BORDER);
            w.corner_radius = CornerRadius::same(9);
            w.fg_stroke = Stroke::new(1.0, FG);
        }
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgb(70, 72, 84));
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
        s.spacing.button_padding = Vec2::new(14.0, 7.0);
        s.spacing.interact_size.y = 32.0;
        s.spacing.item_spacing = Vec2::new(10.0, 8.0);
        s.text_styles.insert(egui::TextStyle::Body, FontId::proportional(14.5));
        s.text_styles.insert(egui::TextStyle::Button, FontId::proportional(14.5));
        s.text_styles.insert(egui::TextStyle::Monospace, mono(13.0));
    });
}

/// Pink circle with a white lightning bolt (src\icon.rs, also the icon of the exe).
fn app_icon() -> egui::IconData {
    egui::IconData { rgba: icon::icon_rgba(64), width: 64, height: 64 }
}

// ------------------------------------------------------------------ shared state (UI <-> worker threads)

#[derive(Clone, Copy, PartialEq)]
enum Tone {
    Dim,
    Fg,
    Good,
    Warn,
    Bad,
}

impl Tone {
    fn color(self) -> Color32 {
        match self {
            Tone::Dim => DIM,
            Tone::Fg => FG,
            Tone::Good => GOOD,
            Tone::Warn => WARN,
            Tone::Bad => BAD,
        }
    }
}

struct Notes {
    tag: String,
    pre: bool,
    lines: Vec<(String, bool)>,
    /// From the runner's own folder (BUILD.txt), not its release notes.
    about: bool,
}

#[derive(Default)]
struct Shared {
    busy: bool,
    running: bool,
    status: String,
    tone: Option<Tone>,
    /// Show "· checked N min ago" after the status.
    checked: bool,
    last_check: Option<Instant>,
    progress: Option<f32>,
    notes: Option<Notes>,
    gpu: Option<c::Gpu>,
    /// Shown once in a dialog: (text, log to offer).
    popup: Option<(String, Option<PathBuf>)>,
    turn_off_auto: bool,
    refresh: bool,
    me: SelfState,
    larp: LarpState,
    /// The newest releases of the chosen runner, for the Release notes page.
    releases: Vec<RelNote>,
    port: Option<Result<pw::Report, String>>,
    port_loading: bool,
    /// PortRadar's Windows builds on GitHub, once loaded.
    radar: Option<Result<Vec<pw::Listed>, String>>,
    /// The game Hotwire started has closed (for --exit-on-close).
    game_ended: bool,
    /// Other runners: what each repository offers (by Portwatch key), once looked up.
    offers: std::collections::BTreeMap<String, Result<Option<ot::Offer>, String>>,
    /// The releases of the Other runner in use: (its key, its releases once loaded).
    other_notes: Option<(String, Option<Result<Vec<RelNote>, String>>)>,
    /// The releases in the Versions window: (runner's key, its releases), once loaded.
    versions: Option<(String, Result<Vec<ot::Version>, String>)>,
    /// Other runners installed by a worker thread, for the App to keep.
    other_done: Vec<(String, ot::Installed)>,
    /// For the welcome page: the runner folders already on this PC (None while searching).
    found: Option<Vec<(c::Layer, PathBuf)>>,
}

#[derive(Clone)]
struct RelNote {
    tag: String,
    pre: bool,
    date: String,
    lines: Vec<(String, bool)>,
}

/// The newest releases with a package for the build, for the Release notes page.
fn rel_notes(releases: &[c::Release], ch: &c::Channel) -> Vec<RelNote> {
    releases
        .iter()
        .filter(|r| c::find_tag(releases, &r.tag_name, ch).is_some())
        .take(12)
        .map(rel_note)
        .collect()
}

fn rel_note(r: &c::Release) -> RelNote {
    RelNote {
        tag: r.tag_name.clone(),
        pre: r.is_test(),
        date: r.published_at.as_deref().and_then(|d| d.get(..10)).unwrap_or("").to_string(),
        lines: c::notes_lines(r.body.as_deref().unwrap_or("")),
    }
}

/// The pages in the sidebar.
#[derive(Clone, Copy, PartialEq)]
enum Page {
    /// The first start: pick a runner before anything is downloaded.
    Welcome,
    Home,
    Runners,
    Notes,
    Status,
    Saves,
    Mods,
    Settings,
}

/// The tabs of the Settings page.
#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Runner,
    Updates,
    Tools,
    Shortcut,
    Hotwire,
}

/// `Hotwire.exe --play vodka --console s --exit-on-close`: start a runner straight away.
struct Cli {
    play: String,
    console: Option<String>,
    exit_on_close: bool,
}

/// What the LARP badge next to the installed version says.
#[derive(Clone, Default, PartialEq)]
enum LarpState {
    #[default]
    Unknown,
    Checking,
    Updating,
    UpToDate,
    /// A newer build for the chosen channel that isn't installed (automatic updates off, or after a restore).
    Available(String),
    Failed,
}

/// A small rounded label. Only `Badge::New` is a button.
#[derive(Clone, Copy, PartialEq)]
enum Badge {
    Ok,
    New,
    Wait,
    Warn,
}

fn badge(ui: &mut egui::Ui, text: &str, kind: Badge) -> egui::Response {
    let (fg, fill, edge) = match kind {
        Badge::Ok => (GOOD, Color32::from_rgb(21, 34, 24), Color32::from_rgb(48, 92, 54)),
        Badge::New => (Color32::from_rgb(20, 10, 16), ACCENT, ACCENT),
        Badge::Wait => (DIM, BTN, BORDER),
        Badge::Warn => (WARN, Color32::from_rgb(40, 32, 18), Color32::from_rgb(112, 86, 40)),
    };
    let text = RichText::new(text).font(semi(13.0)).color(fg);
    if kind == Badge::New {
        let r = ui.add(egui::Button::new(text).fill(fill).stroke(Stroke::new(1.0, edge)).corner_radius(15).min_size(Vec2::new(0.0, 28.0)));
        if r.hovered() {
            ui.painter().rect_stroke(r.rect, 15.0, Stroke::new(1.5, ACCENT_HOVER), egui::StrokeKind::Outside);
        }
        r.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        // Painted at an exact size, so it never stretches to the row's height.
        let galley = egui::WidgetText::from(text).into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Body);
        let size = Vec2::new(galley.size().x + 22.0, 28.0);
        let (rect, r) = ui.allocate_exact_size(size, egui::Sense::hover());
        let p = ui.painter();
        p.rect(rect, 14.0, fill, Stroke::new(1.0, edge), egui::StrokeKind::Inside);
        p.galley(rect.center() - galley.size() / 2.0, galley, fg);
        r
    }
}

fn set_larp(sh: &SharedRef, state: LarpState) {
    sh.lock().unwrap().larp = state;
}

/// Whether `latest` should be offered over `installed`: it differs and isn't older.
fn is_newer_build(installed: Option<&str>, latest: &str) -> bool {
    match installed {
        None => true,
        Some(i) if i == latest => false,
        Some(i) => match (c::parse_version(i), c::parse_version(latest)) {
            (Some(a), Some(b)) => a <= b,
            _ => true,
        },
    }
}

/// Hotwire's own update.
#[derive(Clone, Default)]
enum SelfState {
    #[default]
    Unknown,
    Checking,
    UpToDate,
    Available(c::SelfUpdate),
    Downloading(String, f32),
    /// Swapped in; runs at the next start.
    Installed(String),
    Failed(String),
}

type SharedRef = Arc<Mutex<Shared>>;

fn set_status(sh: &SharedRef, ctx: &egui::Context, text: impl Into<String>, tone: Tone) {
    let mut s = sh.lock().unwrap();
    s.status = text.into();
    s.tone = Some(tone);
    s.checked = false;
    drop(s);
    ctx.request_repaint();
}

// ------------------------------------------------------------------ app

#[derive(Default)]
struct Info {
    have: bool,
    tag: Option<String>,
    game: Option<PathBuf>,
    fps: String,
    dlls_dlss: Vec<c::Dll>,
    dlls_fsr: Vec<c::Dll>,
    /// VODKA: how many of its runtime packages are there.
    runtimes: usize,
    backup: Option<(String, String)>,
    saves: c::SaveSummary,
    /// Copies of the saves, newest first.
    copies: Vec<c::SaveCopy>,
}

/// The chosen layer's name: "LARP" or "VODKA".
fn ln() -> &'static str {
    c::layer().name()
}

struct App {
    settings: c::Settings,
    shared: SharedRef,
    page: Page,
    tab: Tab,
    /// From the command line, handled at the first frame.
    cli: Option<Cli>,
    exit_on_close: bool,
    /// --console: for this one start.
    console_once: Option<String>,
    /// The DLL list window is open.
    show_dlls: bool,
    /// The Versions window is open, for this Other runner (by key).
    show_versions: Option<String>,
    /// What the last thing done on the Saves page led to, shown there.
    saves_note: Option<(String, Tone)>,
    info: Info,
    info_at: Option<Instant>,
    started: bool,
    last_auto: Instant,
    last_self: Instant,
    /// Asked GitHub which runners are still there (once, for the Welcome and Runners pages).
    asked_runners: bool,
    /// Installed Other runners (others.json).
    others: ot::State,
    /// The search box under Not installed.
    search: String,
    /// Other runners new on the lists since last time (None until both lists have loaded).
    new_keys: Option<std::collections::BTreeSet<String>>,
    /// Installed Other runners get updated when this is set: on start, then every 6 hours.
    others_due: bool,
    others_at: Instant,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        setup_style(&cc.egui_ctx);
        dialog::set_owner(cc);
        let shared: SharedRef = Arc::default();
        {
            let sh = shared.clone();
            let ctx = cc.egui_ctx.clone();
            thread::spawn(move || {
                let g = c::gpu();
                sh.lock().unwrap().gpu = Some(g);
                ctx.request_repaint();
            });
        }
        let args: Vec<String> = std::env::args().collect();
        let value = |k: &str| args.iter().position(|a| a.eq_ignore_ascii_case(k)).and_then(|i| args.get(i + 1)).cloned();
        let cli = value("--play").map(|play| Cli { play, console: value("--console"), exit_on_close: args.iter().any(|a| a.eq_ignore_ascii_case("--exit-on-close")) });
        App {
            settings: c::Settings::load(),
            shared,
            page: if args.iter().any(|a| a == "--settings") { Page::Settings } else { Page::Home },
            tab: Tab::Runner,
            cli,
            exit_on_close: false,
            console_once: None,
            show_dlls: std::env::args().any(|a| a == "--dlls"),
            show_versions: None,
            saves_note: None,
            info: Info::default(),
            info_at: None,
            started: false,
            last_auto: Instant::now(),
            last_self: Instant::now(),
            asked_runners: false,
            others: ot::load(),
            search: String::new(),
            new_keys: None,
            others_due: true,
            others_at: Instant::now(),
        }
    }

    fn root(&self) -> PathBuf {
        self.settings.root()
    }

    /// Once per session, in the background: which runners' repositories GitHub still has.
    fn ask_runners(&mut self, ctx: &egui::Context) {
        if std::mem::replace(&mut self.asked_runners, true) {
            return;
        }
        self.load_port(ctx, false);
        let (sh2, ctx2) = (self.shared.clone(), ctx.clone());
        thread::spawn(move || {
            let r = ot::fetch_radar();
            sh2.lock().unwrap().radar = Some(r);
            ctx2.request_repaint();
        });
        let ctx = ctx.clone();
        let sh = self.shared.clone();
        let installed = self.others.clone();
        thread::spawn(move || {
            // Hotwire's runner list first: it can move a runner to another repository.
            if catalog::refresh() == Ok(true) {
                ctx.request_repaint();
            }
            let nvidia = sh.lock().unwrap().gpu.as_ref().is_none_or(|g| g.nvidia || !g.amd);
            for (key, i) in installed {
                let r = ot::look_up(&i.repo, nvidia, Some(&i));
                sh.lock().unwrap().offers.insert(key, r);
            }
            for l in c::LAYERS {
                if !c::is_checked(l) {
                    c::check_available(l);
                }
            }
            if sh.lock().unwrap().found.is_none() {
                let found = c::find_runner_folders();
                sh.lock().unwrap().found = Some(found);
            }
            ctx.request_repaint();
        });
    }

    fn refresh_info(&mut self) {
        let root = self.root();
        let have = c::is_larp_folder(&root);
        self.info = Info {
            have,
            tag: c::installed_tag(&root),
            game: if have { c::game_dir(&root) } else { None },
            fps: c::get_option(&root, "frame_rate").unwrap_or_else(|| "60".into()),
            dlls_dlss: c::dlls(&root, "dlss"),
            dlls_fsr: c::dlls(&root, "fsr"),
            runtimes: rt::present_count(&root),
            backup: c::backup_info().map(|b| (b.tag, b.replaced_by)),
            saves: c::saves_summary(&root),
            copies: c::save_copies(c::layer()),
        };
        self.info_at = Some(Instant::now());
    }

    fn busy(&self) -> bool {
        let s = self.shared.lock().unwrap();
        s.busy || s.running
    }

    // ---------- first start: offer an existing Larp folder
    fn first_run(&mut self) {
        if self.settings.dir().is_none() {
            let mut chosen = None;
            for d in c::find_existing_larp_folders() {
                let r = dialog::message()
                    .set_title("Hotwire")
                    .set_level(rfd::MessageLevel::Info)
                    .set_description(format!(
                        "Found a {} folder:\n\n{}\n\nUse it? Your game folder, settings and shader cache in it are kept, and updates go into it.",
                        ln(),
                        d.display()
                    ))
                    .set_buttons(rfd::MessageButtons::YesNoCancel)
                    .show();
                match r {
                    rfd::MessageDialogResult::Yes => {
                        chosen = Some(d);
                        break;
                    }
                    rfd::MessageDialogResult::No => continue,
                    _ => break,
                }
            }
            self.settings.set_dir(chosen.unwrap_or_else(c::default_root));
            self.settings.save();
        }
        self.refresh_info();
    }

    /// Switches between LARP and VODKA. Each keeps its own folder; the first time VODKA is
    /// picked, Hotwire offers a VODKA folder it finds or asks where to install it.
    fn switch_layer(&mut self, ctx: &egui::Context, to: c::Layer) {
        if self.busy() || self.using(to) {
            return;
        }
        let gpu = self.shared.lock().unwrap().gpu.clone();
        let amd_only = gpu.as_ref().is_some_and(|g| g.amd && !g.nvidia);
        let nvidia_only = gpu.as_ref().is_some_and(|g| g.nvidia && !g.amd);
        let warn = match to {
            c::Layer::Vodka if amd_only => Some("VODKA supports NVIDIA RTX cards only, and this PC has an AMD card: VODKA says AMD cards often crash.".to_string()),
            c::Layer::Bogdy if nvidia_only => Some("VIctory Bogdy is made for AMD Radeon cards: on NVIDIA it is still experimental.".to_string()),
            _ => None,
        };
        if let Some(w) = warn {
            let r = dialog::message()
                .set_title("Hotwire")
                .set_level(rfd::MessageLevel::Warning)
                .set_description(format!("{w}\n\nSwitch to {} anyway?", to.name()))
                .set_buttons(rfd::MessageButtons::YesNo)
                .show();
            if r != rfd::MessageDialogResult::Yes {
                return;
            }
        }
        let before = self.settings.layer.clone();
        self.settings.layer = to.key().into();
        self.settings.saved_layer = None;
        self.settings.saved_other = None;
        c::set_layer(to);
        if self.settings.dir().is_none() {
            let found = c::find_existing_larp_folders();
            let mut chosen = None;
            for d in found {
                let r = dialog::message()
                    .set_title("Hotwire")
                    .set_description(format!("Found a {} folder:\n\n{}\n\nUse it?", to.name(), d.display()))
                    .set_buttons(rfd::MessageButtons::YesNo)
                    .show();
                if r == rfd::MessageDialogResult::Yes {
                    chosen = Some(d);
                    break;
                }
            }
            if chosen.is_none() {
                chosen = dialog::file()
                    .set_title(format!("Choose a folder to install {} into (an empty one, outside the game folder)", to.name()))
                    .pick_folder();
            }
            match chosen {
                Some(d) => self.settings.set_dir(d),
                None => {
                    self.settings.layer = before;
                    c::set_layer(self.settings.layer());
                    return;
                }
            }
        }
        self.settings.other = None;
        self.settings.save();
        {
            let mut s = self.shared.lock().unwrap();
            s.notes = None;
            s.releases.clear();
            s.larp = LarpState::Unknown;
            s.checked = false;
        }
        self.refresh_info();
        set_status(&self.shared, ctx, format!("Switched to {}.", to.name()), Tone::Dim);
        if to == c::Layer::Bogdy && !c::pwsh_installed() {
            set_status(&self.shared, ctx, "Switched to VIctory Bogdy. It needs PowerShell 7: its start script offers to install it.", Tone::Warn);
        }
        if self.settings.auto_update || !self.info.have {
            self.start_update(ctx, false);
        } else {
            self.load_notes(ctx);
        }
    }

    // ---------- update
    fn start_update(&mut self, ctx: &egui::Context, force: bool) {
        {
            let mut s = self.shared.lock().unwrap();
            if s.busy || s.running {
                return;
            }
            s.busy = true;
            s.progress = None;
        }
        self.last_auto = Instant::now();
        let sh = self.shared.clone();
        let ctx = ctx.clone();
        let root = self.root();
        let ch = self.settings.channel.clone();
        thread::spawn(move || {
            if let Err(e) = run_update(&sh, &ctx, &root, c::channel(&ch), force) {
                set_status(&sh, &ctx, format!("Update failed: {e}"), Tone::Bad);
                set_larp(&sh, LarpState::Failed);
            }
            let mut s = sh.lock().unwrap();
            s.busy = false;
            s.progress = None;
            s.refresh = true;
            drop(s);
            ctx.request_repaint();
        });
    }

    /// Only the release notes (and the version of a Larp folder Hotwire didn't install): no update.
    fn load_notes(&self, ctx: &egui::Context) {
        let sh = self.shared.clone();
        let ctx = ctx.clone();
        let root = self.root();
        let ch = self.settings.channel.clone();
        thread::spawn(move || {
            let Ok(rel) = c::fetch_releases() else {
                offline_notes(&sh, &root, c::channel(&ch));
                ctx.request_repaint();
                return;
            };
            if c::installed_tag(&root).is_none() && c::is_larp_folder(&root) {
                c::identify_installed(&root, &rel);
            }
            sh.lock().unwrap().releases = rel_notes(&rel, c::channel(&ch));
            if let Some(f) = c::find_latest(&rel, c::channel(&ch)) {
                let installed = c::installed_tag(&root);
                let tag = f.release.tag_name.clone();
                let mut s = sh.lock().unwrap();
                s.larp = if is_newer_build(installed.as_deref(), &tag) { LarpState::Available(tag) } else { LarpState::UpToDate };
                s.notes = Some(Notes {
                    tag: f.release.tag_name.clone(),
                    pre: f.release.is_test(),
                    lines: c::notes_lines(f.release.body.as_deref().unwrap_or("")),
                    about: false,
                });
                s.refresh = true;
            }
            ctx.request_repaint();
        });
    }

    // ---------- play
    fn play(&mut self, ctx: &egui::Context) {
        if self.busy() {
            return;
        }
        if let Some((key, _)) = self.other() {
            self.play_other(ctx, &key);
            return;
        }
        let root = self.root();
        if !c::is_larp_folder(&root) {
            self.start_update(ctx, false);
            return;
        }
        let l = c::layer();
        let game = match c::game_dir(&root) {
            Some(g) => g,
            // ReVIctory asks for the game in its own launcher.
            None if l == c::Layer::ReVictory => PathBuf::new(),
            None => match self.pick_game_dir() {
                Some(g) => g,
                None => return,
            },
        };
        if self.settings.save_copies && l.hotwire_starts() {
            // If it fails the game still starts: the Saves page shows when the last copy was made.
            let _ = c::copy_saves(l, &root, "before playing");
        }
        let series_s = self.console_once.take().unwrap_or_else(|| self.settings.console.clone()) == "series-s";
        if l == c::Layer::Vodka {
            self.play_vodka(ctx, root, game, series_s);
            return;
        }
        match c::start_game(&root, &game, series_s, self.settings.intro) {
            Err(e) => set_status(&self.shared, ctx, format!("Couldn't start {}: {e}", ln()), Tone::Bad),
            Ok((child, log)) => {
                let (sh, ctx) = (self.shared.clone(), ctx.clone());
                thread::spawn(move || watch_game(&sh, &ctx, child, log));
            }
        }
    }

    /// VODKA: puts in missing runtimes, registers VODKA's NVIDIA driver profile (Windows asks for
    /// administrator permission once if it needs it), then starts the game. On a worker thread.
    fn play_vodka(&mut self, ctx: &egui::Context, root: PathBuf, game: PathBuf, series_s: bool) {
        self.shared.lock().unwrap().busy = true;
        let sh = self.shared.clone();
        let ctx = ctx.clone();
        let intro = self.settings.intro;
        let nvidia = self.shared.lock().unwrap().gpu.as_ref().is_some_and(|g| g.nvidia);
        thread::spawn(move || {
            let started = (|| -> c::Res<(std::process::Child, PathBuf)> {
                install_missing_runtimes(&sh, &ctx, &root)?;
                if nvidia {
                    set_status(&sh, &ctx, "Checking VODKA's NVIDIA driver profile...", Tone::Fg);
                    if c::vodka_nvprofile(&root) == Ok(2) {
                        set_status(&sh, &ctx, "VODKA's NVIDIA driver profile needs administrator permission once: Windows asks...", Tone::Fg);
                        let _ = c::nvidia_heap_fix(&root, 0);
                    }
                }
                c::start_game(&root, &game, series_s, intro)
            })();
            {
                let mut s = sh.lock().unwrap();
                s.busy = false;
                s.progress = None;
            }
            match started {
                Err(e) => set_status(&sh, &ctx, format!("Couldn't start VODKA: {e}"), Tone::Bad),
                Ok((child, log)) => watch_game(&sh, &ctx, child, log),
            }
        });
    }

    /// `--play <runner> [--console s|x] [--exit-on-close]`: start that runner straight away, for a
    /// desktop shortcut or a non-Steam game in Steam. The saved choice of runner stays as it is.
    fn run_cli(&mut self, ctx: &egui::Context, cli: Cli) {
        self.settings.saved_other = Some(self.settings.other.clone());
        let Some(l) = c::LAYERS.into_iter().find(|l| l.key().eq_ignore_ascii_case(cli.play.trim())) else {
            if let Some(key) = self.others.keys().find(|k| k.eq_ignore_ascii_case(cli.play.trim())).cloned() {
                self.settings.other = Some(key.clone());
                self.refresh_info();
                self.check_self(ctx, false);
                self.exit_on_close = cli.exit_on_close;
                self.play_other(ctx, &key);
                return;
            }
            if self.other().is_none() {
                self.first_run();
            }
            let keys: Vec<&str> = c::LAYERS.iter().map(|l| l.key()).chain(self.others.keys().map(String::as_str)).collect();
            set_status(&self.shared, ctx, format!("--play {}: there is no such runner. Use one of: {}.", cli.play, keys.join(", ")), Tone::Warn);
            return;
        };
        self.settings.other = None;
        self.settings.saved_layer = Some(self.settings.layer.clone());
        self.settings.layer = l.key().into();
        c::set_layer(l);
        self.refresh_info();
        self.check_self(ctx, false);
        if !self.info.have {
            set_status(&self.shared, ctx, format!("{} isn't installed in {}. Start Hotwire without --play to install it.", l.name(), self.root().display()), Tone::Warn);
            return;
        }
        self.console_once = cli.console.map(|c| if c.to_ascii_lowercase().starts_with('s') || c.to_ascii_lowercase().ends_with("-s") { "series-s".into() } else { "series-x".into() });
        self.exit_on_close = cli.exit_on_close;
        self.load_notes(ctx);
        self.play(ctx);
    }

    fn pick_game_dir(&mut self) -> Option<PathBuf> {
        let root = self.root();
        if !c::is_larp_folder(&root) {
            set_status(&self.shared, &egui::Context::default(), format!("Install {0} or choose the {0} folder first.", ln()), Tone::Warn);
            return None;
        }
        loop {
            let mut dlg = dialog::file().set_title(format!("Select the game folder (with {})", c::GAME_EXE));
            if let Some(g) = c::game_dir(&root) {
                dlg = dlg.set_directory(g);
            }
            let sel = dlg.pick_folder()?;
            if sel.join(c::GAME_EXE).is_file() {
                let _ = c::save_game_dir(&root, &sel);
                self.refresh_info();
                return Some(sel);
            }
            dialog::message()
                .set_title("Hotwire")
                .set_level(rfd::MessageLevel::Warning)
                .set_description(format!("{} is not in:\n{}\n\nPick the folder of the Xbox Series game.", c::GAME_EXE, sel.display()))
                .set_buttons(rfd::MessageButtons::Ok)
                .show();
        }
    }

    fn choose_larp_folder(&mut self, ctx: &egui::Context) {
        if self.busy() {
            return;
        }
        let mut dlg = dialog::file().set_title(format!("Choose your {} folder (with {}), or an empty folder to install into", ln(), c::layer().exe_rel()));
        let cur = self.root();
        if cur.is_dir() {
            dlg = dlg.set_directory(&cur);
        }
        let Some(mut d) = dlg.pick_folder() else { return };
        if !c::is_larp_folder(&d) && c::is_larp_folder(&d.join(c::layer().folder())) {
            d = d.join(c::layer().folder());
        }
        if !c::is_larp_folder(&d) {
            let r = dialog::message()
                .set_title("Hotwire")
                .set_description(format!("There is no {0} in:\n{1}\n\nInstall {0} into this folder?", ln(), d.display()))
                .set_buttons(rfd::MessageButtons::YesNo)
                .show();
            if r != rfd::MessageDialogResult::Yes {
                return;
            }
        }
        self.settings.set_dir(d);
        self.settings.save();
        self.shared.lock().unwrap().notes = None;
        self.refresh_info();
        self.offer_saves(ctx);
        self.start_update(ctx, false);
    }

    // ---------- Hotwire's own updates
    /// Checks for a newer Hotwire; with `install`, downloads it and swaps it in right away.
    fn check_self(&mut self, ctx: &egui::Context, install: bool) {
        self.last_self = Instant::now();
        if c::is_dev_build() {
            return;
        }
        {
            let mut s = self.shared.lock().unwrap();
            if matches!(s.me, SelfState::Checking | SelfState::Downloading(..) | SelfState::Installed(_)) {
                return;
            }
            s.me = SelfState::Checking;
        }
        let sh = self.shared.clone();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let state = match c::check_self_update() {
                Ok(None) => SelfState::UpToDate,
                Ok(Some(u)) if install => install_self(&sh, &ctx, u),
                Ok(Some(u)) => SelfState::Available(u),
                Err(e) => SelfState::Failed(e),
            };
            sh.lock().unwrap().me = state;
            ctx.request_repaint();
        });
    }

    fn update_self_now(&mut self, ctx: &egui::Context, u: c::SelfUpdate) {
        let sh = self.shared.clone();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let state = install_self(&sh, &ctx, u);
            sh.lock().unwrap().me = state;
            ctx.request_repaint();
        });
    }

    // ---------- saves from older Larp folders
    /// If another Larp folder has a newer save than the one Hotwire uses, offer to copy it over.
    fn offer_saves(&mut self, ctx: &egui::Context) {
        let root = self.root();
        if self.busy() || !c::is_larp_folder(&root) {
            return;
        }
        let Some((from, when)) = c::newer_saves_elsewhere(&root) else { return };
        let key = format!("{}|{}", from.display(), c::secs(when));
        if key == self.settings.ignored_save {
            return;
        }
        let mine = match self.info.saves.newest {
            Some(t) => format!("The folder Hotwire uses has an older save, from {}.", c::ago(t)),
            None => "The folder Hotwire uses has no saves yet.".into(),
        };
        let r = dialog::message()
            .set_title("Hotwire: your saves")
            .set_level(rfd::MessageLevel::Info)
            .set_description(format!(
                "Found a newer save in another runner's folder:\n\n{}\nLast saved {}.\n\n{mine}\n\nCopy that save into the folder Hotwire uses?\nSave files it replaces are backed up first, and your F10 settings are kept.",
                from.display(),
                c::ago(when)
            ))
            .set_buttons(rfd::MessageButtons::YesNo)
            .show();
        if r == rfd::MessageDialogResult::Yes {
            self.import_saves_from(ctx, &from);
        } else {
            self.settings.ignored_save = key;
            self.settings.save();
        }
    }

    /// Shows how something with the saves went, on the Saves page and on Home.
    fn saves_done(&mut self, ctx: &egui::Context, text: impl Into<String>, tone: Tone) {
        let text = text.into();
        self.saves_note = Some((text.clone(), tone));
        set_status(&self.shared, ctx, text, tone);
    }

    fn import_saves_from(&mut self, ctx: &egui::Context, from: &std::path::Path) {
        if self.shared.lock().unwrap().running {
            self.saves_done(ctx, format!("Close {} before copying saves.", ln()), Tone::Warn);
            return;
        }
        match c::import_saves(from, &self.root()) {
            Ok(n) => self.saves_done(ctx, format!("✓  Copied your saves ({n} files) from {}", from.display()), Tone::Good),
            Err(e) => self.saves_done(ctx, format!("Couldn't copy the saves: {e}"), Tone::Bad),
        }
        self.refresh_info();
    }

    fn import_saves_pick(&mut self, ctx: &egui::Context) {
        if self.busy() {
            return;
        }
        let Some(mut d) = dialog::file().set_title("Choose the old LARP or VODKA folder that has your saves").pick_folder() else { return };
        if !c::has_saves(&d) && c::has_saves(&d.join("Larp")) {
            d = d.join("Larp");
        }
        if !c::has_saves(&d) {
            dialog::message()
                .set_title("Hotwire")
                .set_level(rfd::MessageLevel::Warning)
                .set_description(format!("There are no saves in:\n{}\n\nPick a LARP or VODKA folder (the one with data in it).", d.display()))
                .set_buttons(rfd::MessageButtons::Ok)
                .show();
            return;
        }
        let s = c::saves_summary(&d);
        let when = s.newest.map(c::ago).unwrap_or_else(|| "unknown".into());
        let r = dialog::message()
            .set_title("Hotwire: your saves")
            .set_description(format!(
                "Copy the saves from:\n{}\n(last saved {when})\n\ninto the folder Hotwire uses? Save files it replaces are backed up first.",
                d.display()
            ))
            .set_buttons(rfd::MessageButtons::YesNo)
            .show();
        if r == rfd::MessageDialogResult::Yes {
            self.import_saves_from(ctx, &d);
        }
    }

    fn restore(&mut self, ctx: &egui::Context) {
        let Some((tag, _)) = self.info.backup.clone() else { return };
        if self.busy() {
            return;
        }
        let r = dialog::message()
            .set_title("Hotwire")
            .set_description(format!(
                "Put {tag} back?\n\nAutomatic updates will be turned off, or Hotwire would install the newer version again. You can turn them back on in Settings."
            ))
            .set_buttons(rfd::MessageButtons::OkCancel)
            .show();
        if r != rfd::MessageDialogResult::Ok {
            return;
        }
        self.shared.lock().unwrap().busy = true;
        let sh = self.shared.clone();
        let ctx = ctx.clone();
        let root = self.root();
        thread::spawn(move || {
            let newer = c::backup_info().map(|b| b.replaced_by).filter(|t| !t.is_empty());
            match c::restore_backup(&root) {
                Ok(tag) => {
                    let mut s = sh.lock().unwrap();
                    s.turn_off_auto = true;
                    if let Some(n) = newer {
                        s.larp = LarpState::Available(n);
                    }
                    drop(s);
                    set_status(&sh, &ctx, format!("✓  Restored {tag}. Automatic updates are off."), Tone::Good);
                }
                Err(e) => set_status(&sh, &ctx, format!("Restore failed: {e}"), Tone::Bad),
            }
            let mut s = sh.lock().unwrap();
            s.busy = false;
            s.refresh = true;
        });
    }

    fn nvidia_fix(&mut self, ctx: &egui::Context) {
        let mb = if c::layer() == c::Layer::Vodka {
            // vodka.exe nvprofile picks the size itself.
            0
        } else {
            let r = dialog::message()
                .set_title("NVIDIA shader heap fix")
                .set_description("Does your NVIDIA card have 12 GB of video memory (VRAM) or more?\n\nYes = 12 GB or more\nNo = 8 to 10 GB")
                .set_buttons(rfd::MessageButtons::YesNoCancel)
                .show();
            match r {
                rfd::MessageDialogResult::Yes => 2048,
                rfd::MessageDialogResult::No => 1024,
                _ => return,
            }
        };
        let sh = self.shared.clone();
        let ctx = ctx.clone();
        let root = self.root();
        set_status(&sh, &ctx, "Windows asks for administrator permission...", Tone::Fg);
        thread::spawn(move || match c::nvidia_heap_fix(&root, mb) {
            Ok(0 | 3) if mb == 0 => set_status(&sh, &ctx, "✓  VODKA's NVIDIA driver profile is set.", Tone::Good),
            Ok(0) => set_status(&sh, &ctx, format!("✓  NVIDIA shader heap set to {mb} MiB."), Tone::Good),
            Ok(1223) => set_status(&sh, &ctx, "NVIDIA fix cancelled (it needs administrator permission).", Tone::Warn),
            Ok(code) => set_status(&sh, &ctx, format!("NVIDIA fix failed (code {code})."), Tone::Bad),
            Err(e) => set_status(&sh, &ctx, format!("NVIDIA fix failed: {e}"), Tone::Bad),
        });
    }

    // ---------- tools
    fn clear_cache(&mut self, ctx: &egui::Context) {
        if self.busy() {
            return;
        }
        let r = dialog::message()
            .set_title("Clear shader cache")
            .set_level(rfd::MessageLevel::Warning)
            .set_description(format!(
                "Delete {0}'s shader cache (cache\\shaders and cache\\pipelines)?\n\nThe next start builds it again: that takes several minutes, and 30-60 minutes on slower PCs. Your saves and settings are kept.\n\nDo this when the game shows broken graphics or crashes after a driver or {0} update.",
                ln()
            ))
            .set_buttons(rfd::MessageButtons::OkCancel)
            .show();
        if r != rfd::MessageDialogResult::Ok {
            return;
        }
        self.page = Page::Home;
        self.shared.lock().unwrap().busy = true;
        let (sh, ctx, root) = (self.shared.clone(), ctx.clone(), self.root());
        set_status(&sh, &ctx, "Clearing the shader cache...", Tone::Fg);
        thread::spawn(move || {
            match c::clear_shader_cache(&root) {
                Ok(0) => set_status(&sh, &ctx, "The shader cache was already empty.", Tone::Dim),
                Ok(n) => set_status(&sh, &ctx, format!("✓  Shader cache cleared ({}). The next start builds it again.", size_text(n)), Tone::Good),
                Err(e) => set_status(&sh, &ctx, format!("Couldn't clear the shader cache: {e}"), Tone::Bad),
            }
            let mut s = sh.lock().unwrap();
            s.busy = false;
            s.refresh = true;
        });
    }

    fn reset_settings(&mut self, ctx: &egui::Context) {
        if self.busy() {
            return;
        }
        let r = dialog::message()
            .set_title(format!("Reset {} settings", ln()))
            .set_description(format!(
                "Put {name}'s settings (the F10 menu) back to default?\n\nYour current settings are copied to {} first. Saves and options.ini aren't touched.",
                c::settings_backup_root_display(),
                name = ln()
            ))
            .set_buttons(rfd::MessageButtons::OkCancel)
            .show();
        if r != rfd::MessageDialogResult::Ok {
            return;
        }
        self.page = Page::Home;
        match c::reset_larp_settings(&self.root()) {
            Ok(_) => set_status(&self.shared, ctx, format!("✓  {} settings reset to default. The old ones are in settings-backups.", ln()), Tone::Good),
            Err(e) => set_status(&self.shared, ctx, format!("Couldn't reset the settings: {e}"), Tone::Warn),
        }
    }

    fn repair(&mut self, ctx: &egui::Context) {
        let Some(tag) = self.info.tag.clone() else { return };
        let name = ln();
        if self.busy() {
            return;
        }
        let r = dialog::message()
            .set_title(format!("Repair {} files", ln()))
            .set_description(format!(
                "Download {name} {tag} again and put back every file that is missing or damaged?\n\nThe rest stays as it is. Your shader cache, saves and settings aren't touched."
            ))
            .set_buttons(rfd::MessageButtons::OkCancel)
            .show();
        if r != rfd::MessageDialogResult::Ok {
            return;
        }
        self.page = Page::Home;
        {
            let mut s = self.shared.lock().unwrap();
            s.busy = true;
            s.progress = None;
        }
        let (sh, ctx, root) = (self.shared.clone(), ctx.clone(), self.root());
        let ch = self.settings.channel.clone();
        thread::spawn(move || {
            if let Err(e) = run_repair(&sh, &ctx, &root, c::channel(&ch), &tag) {
                set_status(&sh, &ctx, format!("Repair failed: {e}"), Tone::Bad);
            }
            let mut s = sh.lock().unwrap();
            s.busy = false;
            s.progress = None;
            s.refresh = true;
            drop(s);
            ctx.request_repaint();
        });
    }

    /// Versions, GPU, DLLs and the end of play.log, on the clipboard for a bug report.
    fn copy_report(&mut self, ctx: &egui::Context) {
        let gpu = self.shared.lock().unwrap().gpu.clone().unwrap_or_default();
        let root = self.root();
        let console = if self.settings.console == "series-s" { "Xbox Series S" } else { "Xbox Series X" };
        let dll_line = |name: &str, list: &[c::Dll]| {
            let items: Vec<String> = list.iter().map(|d| if d.size.is_some() { d.name.clone() } else { format!("{} (missing)", d.name) }).collect();
            format!("{name}: {}", if items.is_empty() { "none".into() } else { items.join(", ") })
        };
        let mut lines = vec![
            format!("Hotwire {}", c::VERSION),
            format!("{} {}  ·  {}", ln(), self.info.tag.as_deref().unwrap_or("not installed"), c::channel(&self.settings.channel).label),
            format!("Play as: {console}  ·  {} fps  ·  intro {}", self.info.fps, if self.settings.intro { "on" } else { "off" }),
            format!("GPU: {}  ·  driver {}", gpu.name, gpu.driver),
            c::windows_version(),
        ];
        if !c::layer().hotwire_starts() {
            lines.push(format!("{} starts with its own launcher.", ln()));
        } else if c::layer() == c::Layer::Vodka {
            let missing: Vec<&str> = rt::missing(&root).iter().map(|p| p.title).collect();
            lines.push(format!(
                "Runtimes: {} of {}{}",
                self.info.runtimes,
                rt::PACKAGES.len(),
                if missing.is_empty() { String::new() } else { format!("  (missing: {})", missing.join(", ")) }
            ));
        } else {
            lines.push(dll_line("DLSS", &self.info.dlls_dlss));
            lines.push(dll_line("FSR", &self.info.dlls_fsr));
        }
        lines.push(format!("Game folder: {}", if self.info.game.is_some() { "found" } else { "not set" }));
        lines.push(String::new());
        match c::play_log_tail(&root, 40) {
            Some(t) => {
                lines.push("Last lines of logs\\play.log:".into());
                lines.push("```".into());
                lines.push(t);
                lines.push("```".into());
            }
            None => lines.push("No logs\\play.log yet.".into()),
        }
        let mut text = lines.join("\n");
        // Keep the Windows user name out of the report.
        if let Some(home) = std::env::var_os("USERPROFILE").map(|h| h.to_string_lossy().to_string()).filter(|h| !h.is_empty()) {
            text = text.replace(&home, "%USERPROFILE%");
        }
        ctx.copy_text(text);
        self.page = Page::Home;
        set_status(&self.shared, ctx, "✓  Bug report copied: paste it into a GitHub issue.", Tone::Good);
    }

    /// The window that lists the upscaler DLLs and adds a missing one.
    fn dll_window(&mut self, ctx: &egui::Context) {
        let gpu = self.shared.lock().unwrap().gpu.clone();
        let amd = gpu.is_some_and(|g| g.amd && !g.nvidia);
        let (kind, name) = if amd { ("fsr", "FSR") } else { ("dlss", "DLSS") };
        let list = if amd { self.info.dlls_fsr.clone() } else { self.info.dlls_dlss.clone() };
        let dir = c::layer().dll_dir(&self.root(), kind);
        let mut add: Option<String> = None;
        let mut close = false;
        let m = egui::Modal::new(egui::Id::unique("dlls")).show(ctx, |ui| {
            ui.set_width(540.0);
            ui.label(RichText::new(format!("{name} DLLs")).font(semi(19.0)));
            ui.label(RichText::new(format!("{} loads these from {}.", ln(), dir.display())).color(DIM));
            ui.add_space(10.0);
            for d in &list {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::new(10.0, 36.0), egui::Sense::hover());
                    ui.painter().circle_filled(r.center(), 3.5, if d.size.is_some() { GOOD } else { WARN });
                    ui.vertical(|ui| {
                        ui.label(RichText::new(&d.name).font(mono(13.0)));
                        ui.label(RichText::new(&d.what).size(13.0).color(DIM));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| match d.size {
                        Some(s) => {
                            ui.label(RichText::new(format!("✓  {}", size_text(s))).color(GOOD));
                        }
                        None => {
                            if ui.button("Add...").clicked() {
                                add = Some(d.name.clone());
                            }
                            ui.label(RichText::new("Missing").color(WARN));
                        }
                    });
                });
                ui.add_space(4.0);
            }
            ui.add_space(6.0);
            let sdk = if amd { "AMD's FidelityFX SDK" } else { "NVIDIA's DLSS SDK" };
            ui.label(
                RichText::new(format!("A missing DLL can come from another game that has {name}, or from {sdk}. Hotwire copies the file you pick into this folder."))
                    .size(13.0)
                    .color(DIM),
            );
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.button("Open folder").clicked() {
                    let _ = std::fs::create_dir_all(&dir);
                    c::open_path(&dir);
                }
                if ui.button("Close").clicked() {
                    close = true;
                }
            });
        });
        if close || m.should_close() {
            self.show_dlls = false;
        }
        if let Some(n) = add {
            let Some(from) = dialog::file().set_title(format!("Pick {n}")).add_filter("DLL", &["dll"]).set_file_name(&n).pick_file() else { return };
            match c::add_dll(&self.root(), kind, &n, &from) {
                Ok(()) => set_status(&self.shared, ctx, format!("✓  Added {n}"), Tone::Good),
                Err(e) => {
                    dialog::message().set_title("Hotwire").set_level(rfd::MessageLevel::Warning).set_description(&e).set_buttons(rfd::MessageButtons::Ok).show();
                }
            }
            self.refresh_info();
        }
    }

    /// VODKA's runtime packages, which are there, and a button that installs the missing ones.
    fn runtimes_window(&mut self, ctx: &egui::Context) {
        let root = self.root();
        let busy = self.busy();
        let mut install = false;
        let mut close = false;
        let m = egui::Modal::new(egui::Id::unique("runtimes")).show(ctx, |ui| {
            ui.set_width(600.0);
            ui.label(RichText::new("VODKA runtimes").font(semi(19.0)));
            ui.label(RichText::new("VODKA loads these from its folder. Hotwire downloads them from their official sources and checks each file's SHA-256.").color(DIM));
            ui.add_space(10.0);
            for p in rt::PACKAGES {
                let there = rt::present(&root, p);
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::new(10.0, 36.0), egui::Sense::hover());
                    ui.painter().circle_filled(r.center(), 3.5, if there { GOOD } else { WARN });
                    ui.vertical(|ui| {
                        ui.label(RichText::new(p.title).font(semi(14.0)));
                        ui.label(RichText::new(p.detail).size(13.0).color(DIM));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if there {
                            ui.label(RichText::new("✓  Installed").color(GOOD));
                        } else {
                            ui.label(RichText::new("Missing").color(WARN));
                        }
                    });
                });
                ui.add_space(2.0);
            }
            ui.add_space(6.0);
            ui.label(
                RichText::new("Repair VODKA files (Settings → Tools) checks every runtime file and downloads damaged ones again.")
                    .size(13.0)
                    .color(DIM),
            );
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let missing = rt::missing(&root).len();
                if missing > 0 && ui.add_enabled(!busy && self.info.have, egui::Button::new(format!("Install {missing} missing"))).clicked() {
                    install = true;
                }
                if ui.button("Open folder").clicked() {
                    c::open_path(&root);
                }
                if ui.button("Close").clicked() {
                    close = true;
                }
            });
        });
        if close || m.should_close() {
            self.show_dlls = false;
        }
        if install {
            self.show_dlls = false;
            self.shared.lock().unwrap().busy = true;
            let (sh, ctx, root) = (self.shared.clone(), ctx.clone(), root);
            thread::spawn(move || {
                match install_missing_runtimes(&sh, &ctx, &root) {
                    Ok(n) => set_status(&sh, &ctx, format!("✓  Installed {n} VODKA runtime package{}", if n == 1 { "" } else { "s" }), Tone::Good),
                    Err(e) => set_status(&sh, &ctx, format!("Couldn't install a runtime: {e}"), Tone::Bad),
                }
                let mut s = sh.lock().unwrap();
                s.busy = false;
                s.progress = None;
                s.refresh = true;
            });
        }
    }

    // ---------- UI pieces
    // ---------- the Other runner in use
    /// The Other runner in use, if one is: its key and what is installed.
    fn other(&self) -> Option<(String, ot::Installed)> {
        let k = self.settings.other.as_ref()?;
        self.others.get(k).map(|i| (k.clone(), i.clone()))
    }

    /// One of Hotwire's own runners is the one in use.
    fn using(&self, l: c::Layer) -> bool {
        l == c::layer() && self.other().is_none()
    }

    /// The name of the runner in use.
    fn name(&self) -> String {
        self.other().map(|(_, i)| i.name).unwrap_or_else(|| ln().into())
    }

    /// Makes an installed Other runner the one in use: Home, Release notes and Settings are about it.
    fn use_other(&mut self, ctx: &egui::Context, key: &str) {
        let Some(i) = self.others.get(key).cloned() else { return };
        if self.busy() {
            return;
        }
        self.settings.other = Some(key.into());
        self.settings.saved_other = None;
        self.settings.first = false;
        self.settings.save();
        self.show_dlls = false;
        self.page = Page::Home;
        self.refresh_info();
        set_status(&self.shared, ctx, format!("Switched to {}.", i.name), Tone::Dim);
    }

    /// Starts an Other runner. Asks for its exe if that isn't known yet.
    fn play_other(&mut self, ctx: &egui::Context, key: &str) {
        if self.others.get(key).is_some_and(|i| i.exe.is_none()) {
            self.choose_other_exe(key);
        }
        let Some(i) = self.others.get(key).filter(|i| i.exe.is_some()) else { return };
        match ot::start(i) {
            Ok(child) => started_other(&self.shared, ctx, key.into(), i.name.clone(), child),
            Err(e) => set_status(&self.shared, ctx, e, Tone::Bad),
        }
    }

    /// The releases of the Other runner in use, loaded once (again after Reload).
    fn other_releases(&self, ctx: &egui::Context, key: &str, repo: &str) -> Option<Result<Vec<RelNote>, String>> {
        let mut s = self.shared.lock().unwrap();
        if let Some((k, r)) = &s.other_notes {
            if k == key {
                return r.clone();
            }
        }
        s.other_notes = Some((key.into(), None));
        drop(s);
        let (sh, ctx, key, repo) = (self.shared.clone(), ctx.clone(), key.to_string(), repo.to_string());
        thread::spawn(move || {
            let r = ot::releases(&repo).map(|rel| rel.iter().take(12).map(rel_note).collect());
            let mut s = sh.lock().unwrap();
            // Not if the player switched to another one meanwhile.
            if s.other_notes.as_ref().is_some_and(|(k, _)| *k == key) {
                s.other_notes = Some((key, Some(r)));
            }
            drop(s);
            ctx.request_repaint();
        });
        None
    }

    /// Home while an Other runner is in use.
    fn other_left(&mut self, ui: &mut egui::Ui, key: &str, i: &ot::Installed) {
        let ctx = ui.ctx().clone();
        let (status, tone, progress, busy, offer) = {
            let s = self.shared.lock().unwrap();
            (s.status.clone(), s.tone, s.progress, s.busy, s.offers.get(key).cloned())
        };
        let mut update = false;
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{} {}", i.name, i.tag)).font(semi(24.0)));
            ui.add_space(2.0);
            match &offer {
                _ if i.want.pin.is_some() => {
                    badge(ui, "No updates", Badge::Wait).on_hover_text(format!("It stays on {}. Versions, on the Runners page, changes that.", i.tag));
                }
                Some(Ok(Some(ot::Offer::Install { tag, .. }))) if *tag == i.tag => {
                    badge(ui, "✓  Up to date", Badge::Ok).on_hover_text(format!("This is the newest {}", i.name));
                }
                Some(Ok(Some(ot::Offer::Install { tag, .. }))) => {
                    let r = badge(ui, &format!("{tag} available  ·  Update"), Badge::New).on_hover_text(format!("{} {tag} is out: click to install it", i.name));
                    update = r.clicked() && !busy;
                }
                Some(Err(e)) => {
                    badge(ui, "Couldn't check", Badge::Warn).on_hover_text(e);
                }
                _ => {}
            }
        });
        if update {
            self.update_others(&ctx, Some(key));
        }
        if i.exe.is_none() {
            ui.label(RichText::new(format!("Hotwire can't tell which exe starts {}: choose it below.", i.name)).color(WARN));
        }
        ui.label(RichText::new(status).size(16.0).color(tone.unwrap_or(Tone::Dim).color()));
        if let Some(p) = progress {
            progress_line(ui, p);
        }
        ui.add_space(14.0);
        let notes_h = (ui.available_height() - 96.0).max(80.0);
        let rels = self.other_releases(&ctx, key, &i.repo);
        // The notes of the installed version, else of the newest one.
        match rels.as_ref().and_then(|r| r.as_ref().ok()).and_then(|v| v.iter().find(|r| r.tag == i.tag).or(v.first())) {
            Some(n) => {
                ui.label(RichText::new(format!("What's new in {}{}", n.tag, if n.pre { "  (test build)" } else { "" })).font(semi(16.0)));
                ui.add_space(4.0);
                notes_scroll(ui, &n.lines, notes_h - 30.0);
            }
            None => {
                let text = match &rels {
                    None => "Loading the release notes...".to_string(),
                    Some(Err(e)) => format!("Couldn't load the release notes: {e}"),
                    Some(Ok(_)) => String::new(),
                };
                ui.allocate_ui(Vec2::new(ui.available_width(), notes_h), |ui| {
                    ui.set_min_height(notes_h);
                    ui.label(RichText::new(text).color(DIM));
                });
            }
        }
        ui.add_space(16.0);
        ui.horizontal(|ui| {
            if play_button(ui, if i.exe.is_some() { "▶   Play" } else { "Choose exe..." }, !busy) {
                self.play_other(&ctx, key);
            }
            ui.add_space(10.0);
            ui.vertical(|ui| {
                ui.add_space(10.0);
                if let Some(e) = &i.exe {
                    ui.label(RichText::new(format!("Starts {}.", e.display())).color(DIM));
                }
                ui.label(RichText::new(format!("The game folder and the settings are {}'s own.", i.name)).size(13.0).color(DIM));
            });
        });
    }

    fn other_right(&mut self, ui: &mut egui::Ui, key: &str, i: &ot::Installed) {
        let ctx = ui.ctx().clone();
        let busy = self.busy();
        let gpu = self.shared.lock().unwrap().gpu.clone();
        card(ui, "System", |ui| {
            sys_row(ui, &i.name, &i.tag, true, true);
            let gtext = gpu.as_ref().map(|g| if g.driver.is_empty() { g.name.clone() } else { format!("{} · {}", g.name, g.driver) }).unwrap_or_else(|| "checking...".into());
            sys_row(ui, "GPU", &gtext, gpu.as_ref().is_some_and(|g| g.nvidia || g.amd), false);
        });
        ui.add_space(12.0);
        card(ui, "Program", |ui| self.other_program(ui, &ctx, key, i, busy));
        ui.add_space(12.0);
        card(ui, "Play as", |ui| {
            ui.label(RichText::new(format!("Hotwire only installs, updates and starts {}. The game folder, console, frame rate and graphics are set in {} itself.", i.name, i.name)).color(DIM));
        });
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            let b = egui::Button::new(RichText::new("↻  Check for updates").font(semi(14.5))).frame(false);
            if ui.add_enabled(!busy, b).clicked() {
                self.shared.lock().unwrap().other_notes = None;
                self.update_others(&ctx, Some(key));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.checkbox(&mut self.settings.auto_update, "On startup").changed() {
                    self.settings.save();
                }
            });
        });
    }

    /// Where an Other runner is, and the exe Play starts.
    fn other_program(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, key: &str, i: &ot::Installed, busy: bool) {
        let p = i.exe.as_ref().map(|e| i.dir.join(e)).unwrap_or_else(|| i.dir.clone());
        ui.label(RichText::new(p.display().to_string()).font(mono(12.5)).color(DIM));
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui.add_enabled(!busy, egui::Button::new("Choose exe...")).on_hover_text("Pick which exe Play starts").clicked() {
                self.choose_other_exe(key);
            }
            if ui.button("Open").on_hover_text("Opens its folder").clicked() {
                c::open_path(&i.dir);
            }
            if ui.button("Versions").on_hover_text("Install another version, get test builds, or stay on the version you have").clicked() {
                self.open_versions(ctx, key.to_string());
            }
        });
    }

    /// Release notes while an Other runner is in use.
    fn other_notes_page(&mut self, ui: &mut egui::Ui, key: &str, i: &ot::Installed) {
        let ctx = ui.ctx().clone();
        let rels = self.other_releases(&ctx, key, &i.repo);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.set_max_width(820.0);
            page_title(ui, "Release notes", &format!("What changed in {}, newest first, from its releases on GitHub.", i.name));
            ui.horizontal(|ui| {
                if ui.link(format!("{} releases", i.repo)).clicked() {
                    c::open_url(&format!("https://github.com/{}/releases", i.repo));
                }
                if ui.add_enabled(rels.is_some(), egui::Button::new("↻  Reload")).clicked() {
                    self.shared.lock().unwrap().other_notes = None;
                }
            });
            ui.add_space(10.0);
            match &rels {
                None => {
                    ui.label(RichText::new("Loading the releases...").color(DIM));
                }
                Some(Err(e)) => {
                    ui.label(RichText::new(e).color(WARN));
                }
                Some(Ok(v)) => rel_cards(ui, v, Some(&i.tag)),
            }
            ui.add_space(20.0);
        });
    }

    fn main_left(&mut self, ui: &mut egui::Ui) {
        if let Some((key, i)) = self.other() {
            self.other_left(ui, &key, &i);
            return;
        }
        let (status, tone, checked, last, progress, busy, running, larp) = {
            let s = self.shared.lock().unwrap();
            (s.status.clone(), s.tone, s.checked, s.last_check, s.progress, s.busy, s.running, s.larp.clone())
        };
        // The installed LARP version and whether it is the newest for the chosen build.
        let mut install_now = false;
        ui.horizontal(|ui| {
            let v = match &self.info.tag {
                Some(t) => format!("{} {t}", ln()),
                None if self.info.have => format!("{} (version unknown)", ln()),
                None => format!("{} not installed", ln()),
            };
            ui.label(RichText::new(v).font(semi(24.0)));
            ui.add_space(2.0);
            match &larp {
                LarpState::Checking => {
                    badge(ui, "Checking…", Badge::Wait).on_hover_text(format!("Checking GitHub for a new {} version", ln()));
                }
                LarpState::Updating => {
                    let pct = progress.map(|p| format!(" {:.0}%", p * 100.0)).unwrap_or_default();
                    badge(ui, &format!("Updating…{pct}"), Badge::Wait);
                }
                LarpState::UpToDate if self.info.have => {
                    badge(ui, "✓  Up to date", Badge::Ok).on_hover_text(format!("This is the newest {} for your build", ln()));
                }
                LarpState::Available(t) => {
                    let r = badge(ui, &format!("{t} available  ·  Update"), Badge::New).on_hover_text(format!("{} {t} is out: click to install it", ln()));
                    install_now = r.clicked() && !busy && !running;
                }
                LarpState::Failed => {
                    if c::is_gone(c::layer()) {
                        badge(ui, "No updates", Badge::Warn).on_hover_text(c::gone_text(c::layer()));
                    } else {
                        badge(ui, "Couldn't check", Badge::Warn).on_hover_text("The last update check didn't finish: see the line below");
                    }
                }
                _ => {}
            }
        });
        if install_now {
            self.start_update(ui.ctx(), false);
        }
        if !busy {
            let warn = if !self.info.have {
                format!("No {0} yet. Press Install, or choose your existing {0} folder in Settings.", ln())
            } else if self.info.game.is_none() && c::layer() != c::Layer::ReVictory {
                "Choose the game folder (Game → Change...) before playing.".to_string()
            } else {
                String::new()
            };
            if !warn.is_empty() {
                ui.label(RichText::new(warn).color(WARN));
            }
        }
        let mut text = status;
        if checked {
            if let Some(t) = last {
                let m = t.elapsed().as_secs() / 60;
                let when = if m == 0 { "just now".to_string() } else if m < 60 { format!("{m} min ago") } else { format!("{} h ago", m / 60) };
                text = if text.is_empty() {
                    format!("Checked {when}  ·  {}", c::channel(&self.settings.channel).label)
                } else {
                    format!("{text} · checked {when}")
                };
            }
        }
        ui.label(RichText::new(text).size(16.0).color(tone.unwrap_or(Tone::Dim).color()));
        if let Some(p) = progress {
            progress_line(ui, p);
        }
        ui.add_space(14.0);

        let notes_h = (ui.available_height() - 96.0).max(80.0);
        {
            let s = self.shared.lock().unwrap();
            if let Some(n) = &s.notes {
                let title = if n.about { format!("About your {}", n.tag) } else { format!("What's new in {}{}", n.tag, if n.pre { "  (test build)" } else { "" }) };
                ui.label(RichText::new(title).font(semi(16.0)));
                ui.add_space(4.0);
                notes_scroll(ui, &n.lines, notes_h - 30.0);
            } else {
                ui.allocate_space(Vec2::new(10.0, notes_h));
            }
        }

        ui.add_space(16.0);
        ui.horizontal(|ui| {
            let own = !c::layer().hotwire_starts();
            let label = if running {
                if own { "Open..." } else { "Running..." }
            } else if self.info.have {
                if own { "▶   Open" } else { "▶   Play" }
            } else {
                "Install"
            };
            if play_button(ui, label, !busy && !running) {
                self.play(ui.ctx());
            }
            ui.add_space(10.0);
            ui.vertical(|ui| {
                ui.add_space(10.0);
                if !c::layer().hotwire_starts() {
                    ui.label(RichText::new(format!("Opens {}'s own {}.", ln(), if c::layer() == c::Layer::Bogdy { "start script, with your game folder" } else { "launcher" })).color(DIM));
                    ui.label(RichText::new("Pick the console and the graphics settings there.").size(13.0).color(DIM));
                    return;
                }
                let console = if self.settings.console == "series-s" { "Xbox Series S" } else { "Xbox Series X" };
                let intro = if self.settings.intro { "with intro" } else { "skips intro" };
                ui.label(RichText::new(format!("{console}  ·  {} fps  ·  {intro}", self.info.fps)).color(DIM));
                ui.label(RichText::new("Xbox and PlayStation controllers are detected automatically.").size(13.0).color(DIM));
            });
        });
    }

    fn main_right(&mut self, ui: &mut egui::Ui) {
        if let Some((key, i)) = self.other() {
            self.other_right(ui, &key, &i);
            return;
        }
        let busy = self.busy();
        let gpu = self.shared.lock().unwrap().gpu.clone();

        card(ui, "System", |ui| {
            let amd_only = gpu.as_ref().is_some_and(|g| g.amd && !g.nvidia);
            sys_row(ui, "Game folder", if self.info.game.is_some() { "found" } else { "not set" }, self.info.game.is_some(), true);
            let tag = self.info.tag.clone().unwrap_or_else(|| if self.info.have { "unknown".into() } else { "not installed".into() });
            sys_row(ui, ln(), &tag, self.info.tag.is_some(), true);
            let own = !c::layer().hotwire_starts();
            let (name, text, ok, tip) = if own {
                (String::new().leak() as &str, String::new(), true, String::new())
            } else if c::layer() == c::Layer::Vodka {
                let (found, want) = (self.info.runtimes, rt::PACKAGES.len());
                let text = if found == want { format!("{found} installed  ›") } else { format!("{found} of {want}  ›") };
                ("Runtimes", text, found == want, "See VODKA's runtimes: DLSS, Direct3D 12, Streamline and more".to_string())
            } else {
                let (name, list) = if amd_only { ("FSR", &self.info.dlls_fsr) } else { ("DLSS", &self.info.dlls_dlss) };
                let want = c::dll_names(if amd_only { "fsr" } else { "dlss" }).len();
                let found = list.iter().take(want).filter(|d| d.size.is_some()).count();
                let text = if found == want { format!("{found} DLLs  ›") } else { format!("{found} of {want} DLLs  ›") };
                (name, text, found == want, format!("See which {name} DLLs you have"))
            };
            if !own {
                let row = sys_row(ui, name, &text, ok, true);
                let r = ui.interact(row, ui.scope_id().with("dllrow"), egui::Sense::click());
                if r.hovered() {
                    ui.painter().rect_filled(row.expand(2.0), 6.0, Color32::from_white_alpha(8));
                }
                if r.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip).clicked() {
                    self.show_dlls = true;
                }
            }
            let gtext = gpu.as_ref().map(|g| if g.driver.is_empty() { g.name.clone() } else { format!("{} · {}", g.name, g.driver) }).unwrap_or_else(|| "checking...".into());
            sys_row(ui, "GPU", &gtext, gpu.as_ref().is_some_and(|g| g.nvidia || g.amd), false);
        });
        ui.add_space(12.0);

        card(ui, "Game", |ui| {
            match &self.info.game {
                Some(g) => ui.label(RichText::new(g.join(c::GAME_EXE).display().to_string()).font(mono(12.5)).color(DIM)),
                None => ui.label(RichText::new(format!("Not set: pick the folder with {}", c::GAME_EXE)).color(WARN)),
            };
            ui.add_space(4.0);
            if ui.add_enabled(!busy, egui::Button::new("Change...")).clicked() {
                self.pick_game_dir();
            }
        });
        ui.add_space(12.0);

        if !c::layer().hotwire_starts() {
            card(ui, "Play as", |ui| {
                ui.label(RichText::new(format!("{} has its own launcher: the console, frame rate and graphics are set there.", ln())).color(DIM));
            });
        } else {
        card(ui, "Play as", |ui| {
            let w = ui.available_width();
            let label = if self.settings.console == "series-s" { "Xbox Series S  (lighter)" } else { "Xbox Series X  (best quality)" };
            egui::ComboBox::from_id_salt("console").width(w).selected_text(label).show_ui(ui, |ui| {
                let mut changed = ui.selectable_value(&mut self.settings.console, "series-x".to_string(), "Xbox Series X  (best quality)").changed();
                changed |= ui.selectable_value(&mut self.settings.console, "series-s".to_string(), "Xbox Series S  (lighter)").changed();
                if changed {
                    self.settings.save();
                }
            });
            ui.horizontal(|ui| {
                let mut fps = self.info.fps.clone();
                egui::ComboBox::from_id_salt("fps").width(130.0).selected_text(format!("{fps} fps")).show_ui(ui, |ui| {
                    for (v, l) in [("60", "60 fps"), ("40", "40 fps"), ("30", "30 fps (game default)")] {
                        ui.selectable_value(&mut fps, v.to_string(), l);
                    }
                });
                if fps != self.info.fps && self.info.have {
                    match c::set_option(&self.root(), "frame_rate", &fps) {
                        Ok(()) => self.info.fps = fps,
                        Err(e) => set_status(&self.shared, ui.ctx(), format!("Couldn't save the frame rate: {e}"), Tone::Bad),
                    }
                }
                ui.add_space(8.0);
                if ui.checkbox(&mut self.settings.intro, "Intro video").changed() {
                    self.settings.save();
                }
            });
        });
        }
        ui.add_space(14.0);

        ui.horizontal(|ui| {
            let b = egui::Button::new(RichText::new("↻  Check for updates").font(semi(14.5))).frame(false);
            if ui.add_enabled(!busy, b).clicked() {
                self.start_update(ui.ctx(), false);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.checkbox(&mut self.settings.auto_update, "On startup").changed() {
                    self.settings.save();
                }
            });
        });
    }

    fn settings_page(&mut self, ui: &mut egui::Ui) {
        let busy = self.busy();
        let ctx = ui.ctx().clone();
        let l = c::layer();
        let other = self.other();
        page_title(ui, "Settings", &format!("For {}, and for Hotwire itself.", self.name()));
        ui.horizontal(|ui| {
            for (t, label) in [(Tab::Runner, "Runner & game"), (Tab::Updates, "Updates"), (Tab::Tools, "Tools"), (Tab::Shortcut, "Shortcut"), (Tab::Hotwire, "Hotwire")] {
                let on = self.tab == t;
                let b = egui::Button::new(RichText::new(label).font(semi(14.0)).color(if on { Color32::from_rgb(20, 10, 16) } else { FG }))
                    .fill(if on { ACCENT } else { BTN })
                    .corner_radius(16)
                    .min_size(Vec2::new(0.0, 32.0));
                if ui.add(b).clicked() {
                    self.tab = t;
                }
            }
        });
        ui.add_space(14.0);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.set_max_width(820.0);
            match self.tab {
                Tab::Runner => {
                    if let Some((key, i)) = &other {
                        card(ui, &i.name, |ui| self.other_program(ui, &ctx, key, i, busy));
                    } else {
                    card(ui, &format!("{} folder", ln()), |ui| {
                        ui.label(RichText::new(self.root().display().to_string()).font(mono(13.0)));
                        let info = if self.info.have {
                            format!("{} {} is in this folder.", ln(), self.info.tag.clone().unwrap_or_else(|| "(version unknown)".into()))
                        } else {
                            format!("No {} here yet: it will be installed into this folder.", ln())
                        };
                        ui.label(RichText::new(info).size(13.0).color(DIM));
                        ui.horizontal(|ui| {
                            if ui.add_enabled(!busy, egui::Button::new("Choose...")).clicked() {
                                self.choose_larp_folder(&ctx);
                            }
                            if ui.button("Open").clicked() {
                                c::open_path(&self.root());
                            }
                            if ui.button("Other runners...").clicked() {
                                self.go(Page::Runners, &ctx);
                            }
                        });
                    });
                    }
                    ui.add_space(12.0);
                    card(ui, "Runners folder", |ui| {
                        ui.label(RichText::new(c::runners_dir().display().to_string()).color(FG));
                        ui.label(RichText::new("New runners are installed here, each in its own folder. Runners you already have stay where they are: Move to Runners folder, on the Runners page, brings them here.").size(13.0).color(DIM));
                        ui.horizontal(|ui| {
                            if ui.add_enabled(!busy, egui::Button::new("Choose...")).clicked() {
                                if let Some(d) = dialog::file().set_title("Where should Hotwire install runners?").pick_folder() {
                                    self.settings.runners_dir = Some(d.clone());
                                    c::set_runners_dir(Some(d));
                                    self.settings.save();
                                }
                            }
                            if ui.button("Open").clicked() {
                                let d = c::runners_dir();
                                let _ = std::fs::create_dir_all(&d);
                                c::open_path(&d);
                            }
                            if self.settings.runners_dir.is_some() && ui.button("Use the default").on_hover_text(c::default_runners_dir().display().to_string()).clicked() {
                                self.settings.runners_dir = None;
                                c::set_runners_dir(None);
                                self.settings.save();
                            }
                        });
                    });
                    ui.add_space(12.0);
                    if let Some((_, i)) = &other {
                        card(ui, "Game", |ui| {
                            ui.label(RichText::new(format!("The game folder is set in {} itself.", i.name)).color(DIM));
                        });
                        return;
                    }
                    card(ui, "Game", |ui| {
                        let g = self.info.game.as_ref().map(|g| g.join(c::GAME_EXE).display().to_string()).unwrap_or_else(|| "not set".into());
                        ui.label(RichText::new(g).font(mono(13.0)));
                        let help = if l == c::Layer::ReVictory {
                            "ReVIctory asks for the game in its own launcher. Hotwire keeps this one for the other runners.".to_string()
                        } else {
                            format!("Saved as the game's folder in game-dir.txt, in the {} folder. Use the folder of the Xbox Series game.", ln())
                        };
                        ui.label(RichText::new(help).size(13.0).color(DIM));
                        if ui.add_enabled(!busy, egui::Button::new("Change...")).clicked() {
                            self.pick_game_dir();
                        }
                    });
                }
                Tab::Updates => {
                    card(ui, "Updates", |ui| {
                        if ui.checkbox(&mut self.settings.auto_update, "Check for updates on startup and every 6 hours").changed() {
                            self.settings.save();
                        }
                        ui.label(RichText::new("Also updates the Other runners you've installed, unless one is open.").size(13.0).color(DIM));
                        if let Some((key, i)) = &other {
                            let follows = match &i.want {
                                ot::Want { pin: Some(_), .. } => format!("{} stays on {}.", i.name, i.tag),
                                ot::Want { test: true, .. } => format!("{} gets its newest test build.", i.name),
                                _ => format!("{} gets its newest stable version.", i.name),
                            };
                            ui.label(RichText::new(follows).color(DIM));
                            ui.horizontal(|ui| {
                                if ui.button("Versions").clicked() {
                                    self.open_versions(&ctx, key.clone());
                                }
                                if ui.link(format!("{} releases", i.repo)).clicked() {
                                    c::open_url(&format!("https://github.com/{}/releases", i.repo));
                                }
                            });
                            return;
                        }
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Build").color(DIM));
                            if l != c::Layer::Larp {
                                let mut test = c::wants_test(l);
                                let label = |t: bool| c::channel_for(l, "").label.replace(" (newest test)", "").replace(" (stable)", "") + if t { " (newest test)" } else { " (stable)" };
                                ui.add_enabled_ui(!busy, |ui| {
                                    egui::ComboBox::from_id_salt("build").width(260.0).selected_text(label(test)).show_ui(ui, |ui| {
                                        ui.selectable_value(&mut test, false, label(false));
                                        ui.selectable_value(&mut test, true, label(true)).on_hover_text("Also pre-releases: the newest build there is. Test builds may have problems.");
                                    });
                                });
                                if test != c::wants_test(l) {
                                    self.settings.set_test(l, test);
                                    self.settings.save();
                                    self.start_update(&ctx, false);
                                }
                                return;
                            }
                            let before = self.settings.channel.clone();
                            ui.add_enabled_ui(!busy, |ui| {
                                egui::ComboBox::from_id_salt("build").width(260.0).selected_text(c::channel(&self.settings.channel).label).show_ui(ui, |ui| {
                                    for ch in &c::CHANNELS {
                                        ui.selectable_value(&mut self.settings.channel, ch.key.to_string(), ch.label);
                                    }
                                });
                            });
                            if self.settings.channel != before {
                                self.settings.save();
                                self.start_update(&ctx, false);
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Source:").color(DIM));
                            let repo = l.repo();
                            if ui.link(format!("{repo} releases")).clicked() {
                                c::open_url(&format!("https://github.com/{repo}/releases"));
                            }
                        });
                        let b = match &self.info.backup {
                            Some((tag, by)) => format!("Backup of {tag} (from before the update to {by}) is in {}", c::backup_root_display()),
                            None => format!("Before an update, the files it replaces are saved to {}", c::backup_root_display()),
                        };
                        ui.label(RichText::new(b).size(13.0).color(DIM));
                        ui.horizontal(|ui| {
                            if ui.add_enabled(!busy && self.info.backup.is_some(), egui::Button::new("Restore previous version")).clicked() {
                                self.restore(&ctx);
                            }
                            if ui.add_enabled(!busy && self.info.have, egui::Button::new("Reinstall current build")).clicked() {
                                self.start_update(&ctx, true);
                            }
                        });
                    });
                }
                Tab::Tools => {
                    card(ui, "Tools", |ui| {
                        if let Some((_, i)) = &other {
                            ui.label(RichText::new(format!("These tools are for Hotwire's own runners. {} has its own, and its own logs, in its folder.", i.name)).color(DIM));
                            if ui.button("Open folder").clicked() {
                                c::open_path(&i.dir);
                            }
                            return;
                        }
                        let have = self.info.have;
                        let own = !l.hotwire_starts();
                        let why = if self.shared.lock().unwrap().running {
                            format!("Close {} first", ln())
                        } else if own {
                            format!("{} does this in its own launcher", ln())
                        } else {
                            String::new()
                        };
                        let tool = |ui: &mut egui::Ui, label: &str, enabled: bool, help: &str| -> bool {
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                let r = ui.add_enabled(enabled, egui::Button::new(label));
                                let r = if why.is_empty() { r } else { r.on_disabled_hover_text(&why) };
                                ui.label(RichText::new(help).size(13.0).color(DIM));
                                r.clicked()
                            })
                            .inner
                        };
                        if tool(ui, "NVIDIA shader heap fix", !busy && have && !own, "NVIDIA only: run once, and again after a driver update. Windows asks for admin permission.") {
                            self.nvidia_fix(&ctx);
                        }
                        if tool(ui, "Clear shader cache", !busy && have && !own, &format!("Fixes broken graphics or crashes after a driver or {} update. The next start builds the cache again.", ln())) {
                            self.clear_cache(&ctx);
                        }
                        if tool(ui, &format!("Repair {} files", ln()), !busy && self.info.tag.is_some(), "Downloads the release again and puts back only the files that are broken or missing.") {
                            self.repair(&ctx);
                        }
                        if tool(ui, &format!("Reset {} settings", ln()), !busy && have && !own, "Puts the F10 settings back to default. Your current settings are backed up first.") {
                            self.reset_settings(&ctx);
                        }
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if ui.button("Copy bug report").clicked() {
                                self.copy_report(&ctx);
                            }
                            if ui.button("Open logs").clicked() {
                                c::open_path(&c::logs_dir(l, &self.root()));
                            }
                            ui.label(RichText::new("Versions, GPU, DLLs and the end of play.log, ready to paste into a GitHub issue.").size(13.0).color(DIM));
                        });
                    });
                }
                Tab::Shortcut => {
                    card(ui, "Start from a shortcut or from Steam", |ui| {
                        let name = self.name();
                        let args = format!("--play {} --exit-on-close", other.as_ref().map_or(l.key(), |(k, _)| k.as_str()));
                        ui.label(if other.is_some() {
                            format!("Starts {name} right away, and closes Hotwire when {name} closes.")
                        } else {
                            format!("Starts {name} right away, with your Play as settings, and closes Hotwire when the game ends.")
                        });
                        ui.add_space(4.0);
                        ui.label(RichText::new(format!("Hotwire.exe {args}")).font(mono(14.0)));
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            if ui.button("Create desktop shortcut").clicked() {
                                match c::create_shortcut(&format!("{name} (Hotwire)"), &args) {
                                    Ok(p) => set_status(&self.shared, &ctx, format!("✓  Shortcut made: {}", p.display()), Tone::Good),
                                    Err(e) => set_status(&self.shared, &ctx, format!("Couldn't make the shortcut: {e}"), Tone::Bad),
                                }
                            }
                            if ui.button("Copy launch options").clicked() {
                                ctx.copy_text(args.clone());
                                set_status(&self.shared, &ctx, "✓  Launch options copied.", Tone::Good);
                            }
                        });
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("Steam: Games → Add a Non-Steam Game, pick Hotwire.exe, then paste the launch options into its Properties → Launch Options. For Hotwire's own runners, add --console s or --console x to pick the console for that start only. Runners: larp, larp-amd, vodka, revictory, bogdy, and the ones you've installed from the lists.")
                                .size(13.0)
                                .color(DIM),
                        );
                        let status = self.shared.lock().unwrap().status.clone();
                        if status.starts_with("✓  Shortcut") || status.starts_with("✓  Launch options") || status.starts_with("Couldn't make") {
                            ui.add_space(4.0);
                            ui.label(RichText::new(status).color(GOOD));
                        }
                    });
                }
                Tab::Hotwire => {
                    card(ui, "Hotwire", |ui| {
                        let me = self.shared.lock().unwrap().me.clone();
                        let state = match &me {
                            _ if c::is_dev_build() => "This is a development build: it never updates itself.".to_string(),
                            SelfState::Unknown => "Not checked yet.".into(),
                            SelfState::Checking => "Checking for a new version...".into(),
                            SelfState::UpToDate => "✓  This is the newest version.".into(),
                            SelfState::Available(u) => format!("Version {} is available.", u.version),
                            SelfState::Downloading(v, p) => format!("Downloading {v}... {:.0}%", p * 100.0),
                            SelfState::Installed(v) => format!("Version {v} is installed: restart Hotwire to use it."),
                            SelfState::Failed(e) => format!("Couldn't check: {e}"),
                        };
                        ui.label(RichText::new(format!("Hotwire {}", c::VERSION)).font(mono(14.0)));
                        ui.label(RichText::new(state).size(13.0).color(DIM));
                        if ui.checkbox(&mut self.settings.auto_self, "Install new versions of Hotwire by itself").changed() {
                            self.settings.save();
                        }
                        ui.horizontal(|ui| {
                            let checking = matches!(me, SelfState::Checking | SelfState::Downloading(..));
                            match &me {
                                SelfState::Available(u) => {
                                    if ui.button("Update now").clicked() {
                                        self.update_self_now(&ctx, u.clone());
                                    }
                                }
                                SelfState::Installed(_) => {
                                    let running = self.shared.lock().unwrap().running;
                                    if ui.add_enabled(!running, egui::Button::new("Restart now")).on_disabled_hover_text(format!("Close {} first", ln())).clicked() {
                                        c::restart_self();
                                    }
                                }
                                _ => {
                                    if ui.add_enabled(!checking && !c::is_dev_build(), egui::Button::new("Check for Hotwire update")).clicked() {
                                        if matches!(me, SelfState::Failed(_) | SelfState::UpToDate | SelfState::Unknown) {
                                            self.shared.lock().unwrap().me = SelfState::Unknown;
                                        }
                                        self.check_self(&ctx, self.settings.auto_self);
                                    }
                                }
                            }
                            if ui.link(format!("{} releases", c::SELF_REPO)).clicked() {
                                c::open_url(&format!("https://github.com/{}/releases", c::SELF_REPO));
                            }
                        });
                    });
                }
            }
            ui.add_space(20.0);
        });
    }

    // ---------- navigation
    fn go(&mut self, page: Page, ctx: &egui::Context) {
        self.saves_note = None;
        self.page = page;
        self.refresh_info();
        match page {
            Page::Runners | Page::Status => self.load_port(ctx, false),
            Page::Notes if self.other().is_none() && self.shared.lock().unwrap().releases.is_empty() => self.load_notes(ctx),
            _ => {}
        }
    }

    /// Portwatch VI's data, on a worker thread.
    fn load_port(&self, ctx: &egui::Context, again: bool) {
        {
            let mut s = self.shared.lock().unwrap();
            if s.port_loading || (!again && s.port.is_some()) {
                return;
            }
            s.port_loading = true;
        }
        let (sh, ctx) = (self.shared.clone(), ctx.clone());
        thread::spawn(move || {
            let r = pw::fetch();
            let mut s = sh.lock().unwrap();
            s.port = Some(r);
            s.port_loading = false;
            drop(s);
            ctx.request_repaint();
        });
    }

    fn sidebar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        ui.add_space(20.0);
        ui.label(RichText::new("Hotwire").font(black(28.0)).color(ACCENT));
        ui.add_space(22.0);
        let groups: [(&str, &[(Page, &str, &str)]); 3] = [
            ("PLAY", &[(Page::Home, "🏠", "Home"), (Page::Runners, "🚀", "Runners")]),
            ("NEWS", &[(Page::Notes, "📰", "Release notes"), (Page::Status, "📊", "Port status")]),
            ("LIBRARY", &[(Page::Saves, "💾", "Saves"), (Page::Mods, "🔧", "Mods")]),
        ];
        for (group, items) in groups {
            ui.label(RichText::new(group).size(11.5).color(DIM));
            ui.add_space(2.0);
            for (p, icon, label) in items {
                if nav_item(ui, icon, label, self.page == *p) {
                    self.go(*p, &ctx);
                }
            }
            ui.add_space(12.0);
        }
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            ui.add_space(18.0);
            self.self_badge(ui);
            ui.add_space(4.0);
            ui.label(RichText::new(format!("Hotwire {}", c::VERSION)).font(mono(13.0)).color(DIM));
            ui.add_space(10.0);
            if nav_item(ui, "⚙", "Settings", self.page == Page::Settings) {
                self.go(Page::Settings, &ctx);
            }
        });
    }

    /// Hotwire's own version: up to date, or a newer one to install.
    fn self_badge(&mut self, ui: &mut egui::Ui) {
        let (me, running) = {
            let s = self.shared.lock().unwrap();
            (s.me.clone(), s.running)
        };
        let ctx = ui.ctx().clone();
        match &me {
            _ if c::is_dev_build() => {
                badge(ui, "dev build", Badge::Wait).on_hover_text("A build run from the project folder never updates itself.");
            }
            SelfState::Unknown => {
                badge(ui, "Not checked", Badge::Wait);
            }
            SelfState::Checking => {
                badge(ui, "Checking…", Badge::Wait).on_hover_text("Checking GitHub for a new version of Hotwire");
            }
            SelfState::UpToDate => {
                badge(ui, "✓  Up to date", Badge::Ok).on_hover_text("This is the newest version of Hotwire");
            }
            SelfState::Available(u) => {
                let r = badge(ui, &format!("Update to {}", u.version), Badge::New).on_hover_text(format!("Hotwire {} is out: click to download it", u.version));
                if r.clicked() {
                    self.update_self_now(&ctx, u.clone());
                }
            }
            SelfState::Downloading(v, p) => {
                badge(ui, &format!("{v}… {:.0}%", p * 100.0), Badge::Wait);
            }
            SelfState::Installed(v) => {
                let tip = if running { format!("Close {} first, then click to restart Hotwire", ln()) } else { "The new version is installed: click to restart Hotwire".to_string() };
                let r = badge(ui, &format!("Restart for {v}"), Badge::New).on_hover_text(tip);
                if r.clicked() && !running {
                    c::restart_self();
                }
            }
            SelfState::Failed(e) => {
                badge(ui, "Couldn't check", Badge::Warn).on_hover_text(format!("Couldn't check for a new Hotwire: {e}"));
            }
        }
    }

    // ---------- Welcome (first start)
    fn welcome_page(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let (gpu, port, found) = {
            let s = self.shared.lock().unwrap();
            (s.gpu.clone(), s.port.clone(), s.found.clone())
        };
        let amd_only = gpu.as_ref().is_some_and(|g| g.amd && !g.nvidia);
        self.ask_runners(&ctx);
        let suggested = suggested_for(amd_only);
        let busy = self.busy();
        let best: Vec<String> = self.welcome_split(&self.merged_lists()).0.into_iter().map(|b| b.name).collect();
        let mut pick: Option<(c::Layer, Option<PathBuf>)> = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.set_max_width(900.0);
            ui.label(RichText::new("Welcome to Hotwire").font(black(34.0)).color(ACCENT));
            ui.add_space(4.0);
            ui.label(RichText::new("Which runner do you want to play with?").font(semi(20.0)));
            ui.label(
                RichText::new("Hotwire downloads the one you pick, keeps it up to date and starts the game with it. You can add or switch runners later, on the Runners page.")
                    .color(DIM),
            );
            ui.add_space(6.0);
            let gpu_line = match &gpu {
                Some(g) => format!("Your graphics card: {}. Best for it: {}.", g.name, suggested.iter().map(|l| l.name().to_string()).chain(best.iter().cloned()).collect::<Vec<_>>().join(", ")),
                None => "Looking at your graphics card...".into(),
            };
            ui.label(RichText::new(gpu_line).color(FG));
            ui.add_space(14.0);
            let mut order: Vec<c::Layer> = suggested.to_vec();
            let listed = |l: &c::Layer| !catalog::retired(*l) || self.is_mine(*l);
            order.extend(c::LAYERS.into_iter().filter(|l| !suggested.contains(l) && !c::is_gone(*l) && listed(l)));
            order.extend(c::LAYERS.into_iter().filter(|l| !suggested.contains(l) && c::is_gone(*l) && listed(l)));
            for (i, l) in order.into_iter().enumerate() {
                // Other runners that fit the card and score well go right after Hotwire's suggestions.
                if i == suggested.len() && gpu.is_some() {
                    self.others_section(ui, busy, Which::Best);
                }
                let here: Vec<PathBuf> = found.as_ref().map(|f| f.iter().filter(|(fl, _)| *fl == l).map(|(_, d)| d.clone()).collect()).unwrap_or_default();
                card_frame(ui, i == 0 && gpu.is_some(), |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(l.name()).font(semi(18.0)));
                        ui.label(RichText::new(l.cards()).size(13.0).color(DIM));
                        let gone = c::is_gone(l);
                        if gone {
                            badge(ui, "Not on GitHub any more", Badge::Warn);
                        } else if gpu.is_some() && i == 0 {
                            badge(ui, "Best for your card", Badge::Ok);
                        } else if suggested.contains(&l) {
                            badge(ui, "Suggested", Badge::Wait);
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if gone {
                                if here.is_empty() {
                                    let b = egui::Button::new(RichText::new("Install").font(semi(14.0)).color(Color32::from_rgb(20, 10, 16))).fill(ACCENT).stroke(Stroke::NONE).min_size(Vec2::new(84.0, 32.0));
                                    ui.add_enabled(false, b).on_disabled_hover_text(cant_install(l));
                                } else {
                                    let b = egui::Button::new(RichText::new("Use copy on PC").font(semi(14.0)).color(Color32::from_rgb(20, 10, 16))).fill(ACCENT).stroke(Stroke::NONE).min_size(Vec2::new(84.0, 32.0));
                                    if ui.add(b).on_hover_text(format!("Plays the {} you have. It can't be updated.", l.name())).clicked() {
                                        pick = Some((l, here.first().cloned()));
                                    }
                                }
                                if ui.button("Other folder...").on_hover_text(format!("Pick a {} folder you already have", l.name())).clicked() {
                                    pick = Some((l, None));
                                }
                                return;
                            }
                            let b = egui::Button::new(RichText::new("Install").font(semi(14.0)).color(Color32::from_rgb(20, 10, 16))).fill(ACCENT).stroke(Stroke::NONE).min_size(Vec2::new(84.0, 32.0));
                            if ui.add(b).on_hover_text(format!("Downloads {} into {}", l.name(), c::default_root_of(l).display())).clicked() {
                                pick = Some((l, Some(c::default_root_of(l))));
                            }
                            if let Some(d) = here.first() {
                                if ui.button("Use copy on PC").on_hover_text(format!("Uses the {} copy Hotwire found in {}, without downloading", l.name(), d.display())).clicked() {
                                    pick = Some((l, Some(d.clone())));
                                }
                            }
                            if ui.button("Other folder...").on_hover_text(format!("Pick your own {} folder, or an empty folder to install it into", l.name())).clicked() {
                                pick = Some((l, None));
                            }
                        });
                    });
                    if c::is_gone(l) && !here.is_empty() {
                        ui.label(RichText::new(format!("{} Your copy still plays, but it won't get updates.", c::gone_text(l))).color(WARN));
                    } else {
                        ui.label(RichText::new(l.blurb()).color(DIM));
                    }
                    if let Some(d) = here.first() {
                        ui.label(RichText::new(format!("A copy is on this PC: {}", d.display())).size(13.0).color(DIM));
                    }
                    if let Some(Ok(r)) = &port {
                        if let Some((n, b)) = r.ranked.iter().enumerate().find(|(_, b)| b.key == l.portwatch_key()) {
                            ui.label(RichText::new(format!("Portwatch VI: #{}  ·  {:.1} / 100  ·  {}  ·  {} testers", n + 1, b.score, b.reached, b.testers)).size(13.0).color(DIM));
                        }
                    }
                });
                ui.add_space(10.0);
            }
            if found.is_none() {
                ui.label(RichText::new("Looking for runners that are already on this PC...").size(13.0).color(DIM));
            }
            ui.add_space(16.0);
            ui.label(RichText::new("More runners").font(semi(20.0)));
            ui.label(RichText::new("From Portwatch VI and PortRadar, from their own GitHub releases. Not checked by Hotwire: install only what you trust. They're also on the Runners page, under Not installed.").color(DIM));
            ui.add_space(8.0);
            self.others_section(ui, busy, Which::More);
            ui.add_space(20.0);
        });
        if let Some((l, dir)) = pick {
            self.welcome_pick(&ctx, l, dir);
        }
    }

    /// The first runner: with `dir` None, the player picks the folder.
    fn welcome_pick(&mut self, ctx: &egui::Context, l: c::Layer, dir: Option<PathBuf>) {
        let gpu = self.shared.lock().unwrap().gpu.clone();
        let warn = match l {
            c::Layer::Vodka if gpu.as_ref().is_some_and(|g| g.amd && !g.nvidia) => Some("VODKA supports NVIDIA RTX cards only, and this PC has an AMD card: VODKA says AMD cards often crash."),
            c::Layer::Bogdy if gpu.as_ref().is_some_and(|g| g.nvidia && !g.amd) => Some("VIctory Bogdy is made for AMD Radeon cards: on NVIDIA it is still experimental."),
            _ => None,
        };
        if let Some(w) = warn {
            let r = dialog::message()
                .set_title("Hotwire")
                .set_level(rfd::MessageLevel::Warning)
                .set_description(format!("{w}\n\nUse {} anyway?", l.name()))
                .set_buttons(rfd::MessageButtons::YesNo)
                .show();
            if r != rfd::MessageDialogResult::Yes {
                return;
            }
        }
        let dir = match dir {
            Some(d) => d,
            None => {
                let Some(mut d) = dialog::file()
                    .set_title(format!("Choose your {0} folder, or an empty folder to install {0} into (outside the game folder)", l.name()))
                    .pick_folder()
                else {
                    return;
                };
                if !c::is_folder(l, &d) && c::is_folder(l, &d.join(l.folder())) {
                    d = d.join(l.folder());
                }
                d
            }
        };
        if c::is_gone(l) && !c::is_folder(l, &dir) {
            dialog::message()
                .set_title("Hotwire")
                .set_level(rfd::MessageLevel::Warning)
                .set_description(format!("{}\n\nThat folder has no {}, and Hotwire can't download it. Pick another runner, or a folder that already has {}.", c::gone_text(l), l.name(), l.name()))
                .show();
            return;
        }
        self.settings.layer = l.key().into();
        c::set_layer(l);
        self.settings.set_dir(dir);
        self.settings.first = false;
        self.settings.save();
        self.page = Page::Home;
        self.refresh_info();
        if l == c::Layer::Bogdy && !c::pwsh_installed() {
            set_status(&self.shared, ctx, "VIctory Bogdy needs PowerShell 7: its start script offers to install it.", Tone::Warn);
        }
        self.offer_saves(ctx);
        self.start_update(ctx, false);
    }

    // ---------- Runners
    fn runners_page(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let busy = self.busy();
        let gpu = self.shared.lock().unwrap().gpu.clone();
        let amd_only = gpu.as_ref().is_some_and(|g| g.amd && !g.nvidia);
        self.ask_runners(&ctx);
        let suggested = suggested_for(amd_only);
        let (port, found) = {
            let s = self.shared.lock().unwrap();
            (s.port.clone(), s.found.clone())
        };
        // (runner, folder to use or install into; None: let the player pick one)
        let mut pick: Option<(c::Layer, Option<PathBuf>)> = None;
        // (runner, true: take it off the list; false: put it back)
        let mut hide: Option<(c::Layer, bool)> = None;
        let mut mv: Option<c::Layer> = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.set_max_width(860.0);
            page_title(ui, "Runners", "Hotwire installs, updates and starts the runner you pick. Each keeps its own folder, saves and settings, so you can switch back and forth.");
            if let Some(g) = gpu.as_ref().filter(|_| !suggested.is_empty()) {
                let names: Vec<&str> = suggested.iter().map(|l| l.name()).collect();
                ui.label(RichText::new(format!("Suggested for your {}: {}", g.name, names.join(", "))).color(DIM));
                ui.add_space(10.0);
            }
            self.busy_line(ui);
            for l in c::LAYERS {
                if self.is_mine(l) {
                    self.builtin_card(ui, l, busy, &suggested, &port, &found, &mut pick, &mut hide, &mut mv);
                }
            }
            self.others_section(ui, busy, Which::Mine);
            ui.add_space(26.0);
            ui.label(RichText::new("Not installed").font(semi(22.0)));
            ui.label(
                RichText::new("Hotwire's own runners you don't have, and every other runner Portwatch VI or PortRadar lists, from its own GitHub releases. Install one and it moves up to your runners; Remove puts it back here, without deleting its files.")
                    .color(DIM),
            );
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("🔍  Search by name or GitHub repository").desired_width(340.0));
                if !self.search.is_empty() && ui.button("Clear").clicked() {
                    self.search.clear();
                }
            });
            ui.add_space(10.0);
            let mut shown = 0;
            for l in c::LAYERS {
                if !self.is_mine(l) && !catalog::retired(l) && matches_search(&self.search, l.name(), l.repo()) {
                    self.builtin_card(ui, l, busy, &suggested, &port, &found, &mut pick, &mut hide, &mut mv);
                    shown += 1;
                }
            }
            shown += self.others_section(ui, busy, Which::NotInstalled);
            if shown == 0 && !self.search.trim().is_empty() {
                ui.label(RichText::new(format!("No runner matches \"{}\".", self.search.trim())).color(DIM));
            }
            ui.add_space(20.0);
        });
        if let Some((l, remove)) = hide {
            self.hide_runner(&ctx, l, remove);
        }
        if let Some((l, dir)) = pick {
            self.use_runner(&ctx, l, dir);
        }
        if let Some(l) = mv {
            let from = self.settings.root_of(l);
            let to = c::runners_dir().join(l.folder());
            if self.confirm_move(l.name(), &from, &to) {
                match c::move_folder(&from, &to) {
                    Ok(()) => {
                        self.settings.set_dir_of(l, to.clone());
                        self.settings.save();
                        if l == c::layer() {
                            self.refresh_info();
                        }
                        set_status(&self.shared, &ctx, format!("Moved {} to {}.", l.name(), to.display()), Tone::Good);
                    }
                    Err(e) => move_failed(&e),
                }
            }
        }
    }

    fn confirm_move(&self, name: &str, from: &std::path::Path, to: &std::path::Path) -> bool {
        dialog::message()
            .set_title("Hotwire")
            .set_description(format!("Move {name} to the Runners folder?\n\nFrom: {}\nTo: {}\n\nEverything in it moves along: settings, saves, shader cache and mods.", from.display(), to.display()))
            .set_buttons(rfd::MessageButtons::YesNo)
            .show()
            == rfd::MessageDialogResult::Yes
    }

    /// Use or install a runner from the Runners or Port status page: `dir` is the folder it is
    /// in or goes into (None: the player picks one). Goes to Home, where the download shows.
    fn use_runner(&mut self, ctx: &egui::Context, l: c::Layer, dir: Option<PathBuf>) {
        let dir = match dir {
            Some(d) => d,
            None => {
                let Some(mut d) = dialog::file()
                    .set_title(format!("Choose your {0} folder, or an empty folder to install {0} into (outside the game folder)", l.name()))
                    .pick_folder()
                else {
                    return;
                };
                if !c::is_folder(l, &d) && c::is_folder(l, &d.join(l.folder())) {
                    d = d.join(l.folder());
                }
                d
            }
        };
        if c::is_gone(l) && !c::is_folder(l, &dir) {
            dialog::message()
                .set_title("Hotwire")
                .set_level(rfd::MessageLevel::Warning)
                .set_description(format!("{}\n\nThat folder has no {}, and Hotwire can't download it.", c::gone_text(l), l.name()))
                .show();
            return;
        }
        let before = self.settings.dir_of(l).cloned();
        self.settings.set_dir_of(l, dir);
        self.switch_layer(ctx, l);
        if self.using(l) {
            if self.settings.hidden.remove(l.key()) {
                self.settings.save();
            }
            self.page = Page::Home;
        } else {
            // Switching was cancelled: the runner keeps the folder it had.
            match before {
                Some(d) => self.settings.set_dir_of(l, d),
                None => {
                    self.settings.dirs.remove(l.key());
                }
            }
        }
    }

    /// A runner the player has: the one in use, or one installed in its folder and not removed.
    fn is_mine(&self, l: c::Layer) -> bool {
        self.using(l) || (c::is_folder(l, &self.settings.root_of(l)) && !self.settings.hidden.contains(l.key()))
    }

    /// While Hotwire is busy: what it is doing, for pages other than Home.
    fn busy_line(&self, ui: &mut egui::Ui) {
        let (busy, status, progress) = {
            let s = self.shared.lock().unwrap();
            (s.busy, s.status.clone(), s.progress)
        };
        if !busy || status.is_empty() {
            return;
        }
        ui.label(RichText::new(status).color(FG));
        if let Some(p) = progress {
            ui.add(egui::ProgressBar::new(p).desired_height(6.0).fill(ACCENT));
        }
        ui.add_space(10.0);
    }

    /// Takes one of Hotwire's own runners off the list (keeping its files), or puts it back.
    fn hide_runner(&mut self, ctx: &egui::Context, l: c::Layer, remove: bool) {
        if remove {
            let root = self.settings.root_of(l);
            let r = dialog::message()
                .set_title("Hotwire")
                .set_description(format!(
                    "Remove {} from your runners?\n\nNo files are deleted: it stays in\n{}\n\nIt goes to the Not installed list. Use or Add back puts it back.",
                    l.name(),
                    root.display()
                ))
                .set_buttons(rfd::MessageButtons::YesNo)
                .show();
            if r != rfd::MessageDialogResult::Yes {
                return;
            }
            self.settings.hidden.insert(l.key().to_string());
            set_status(&self.shared, ctx, format!("Removed {} from your runners. Its files are still in {}.", l.name(), root.display()), Tone::Dim);
        } else {
            self.settings.hidden.remove(l.key());
            set_status(&self.shared, ctx, format!("{} is back on your runners.", l.name()), Tone::Dim);
        }
        self.settings.save();
    }

    #[allow(clippy::too_many_arguments)]
    fn builtin_card(
        &self,
        ui: &mut egui::Ui,
        l: c::Layer,
        busy: bool,
        suggested: &[c::Layer],
        port: &Option<Result<pw::Report, String>>,
        found: &Option<Vec<(c::Layer, PathBuf)>>,
        pick: &mut Option<(c::Layer, Option<PathBuf>)>,
        hide: &mut Option<(c::Layer, bool)>,
        mv: &mut Option<c::Layer>,
    ) {
        let mine = self.is_mine(l);
        let cur = self.using(l);
        let root = self.settings.root_of(l);
        let have = c::is_folder(l, &root);
        let tag = c::installed_tag_for(l, &root);
        // A copy elsewhere on this PC, when the chosen folder has none.
        let here = if have { None } else { found.as_ref().and_then(|f| f.iter().find(|(fl, _)| *fl == l).map(|(_, d)| d.clone())) };
        card_frame(ui, cur, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(l.name()).font(semi(18.0)));
                ui.add_space(4.0);
                gpu_chips(ui, l.gpus());
                let gone = c::is_gone(l);
                if gone {
                    badge(ui, "Not on GitHub any more", Badge::Warn);
                } else if suggested.contains(&l) {
                    badge(ui, "Suggested", Badge::Wait);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if !gone && ui.button("GitHub").on_hover_text(format!("github.com/{}", l.repo())).clicked() {
                        c::open_url(&format!("https://github.com/{}", l.repo()));
                    }
                    if cur {
                        badge(ui, "✓  In use", Badge::Ok);
                        return;
                    }
                    // Use: it is installed. Install: Hotwire downloads it first.
                    let install = !have;
                    let b = egui::Button::new(RichText::new(if install { "Install" } else { "Use" }).font(semi(14.0)).color(Color32::from_rgb(20, 10, 16)))
                        .fill(ACCENT)
                        .stroke(Stroke::NONE)
                        .min_size(Vec2::new(72.0, 30.0));
                    let why = if busy { "Wait until Hotwire is done, or close the game".to_string() } else { cant_install(l) };
                    let hover = if have { format!("Switches to {}", l.name()) } else { format!("Downloads {} into {} and switches to it", l.name(), root.display()) };
                    if ui.add_enabled(!busy && !(gone && install), b).on_hover_text(hover).on_disabled_hover_text(why).clicked() {
                        *pick = Some((l, Some(root.clone())));
                    }
                    if mine {
                        if ui.add_enabled(!busy, egui::Button::new("Remove")).on_hover_text("Takes it off your runners. Its files stay where they are.").clicked() {
                            *hide = Some((l, true));
                        }
                    } else if have {
                        if ui.button("Add back").on_hover_text("Puts it back on your runners, without switching to it").clicked() {
                            *hide = Some((l, false));
                        }
                    }
                    if let Some(d) = &here {
                        if ui.add_enabled(!busy, egui::Button::new("Use copy on PC")).on_hover_text(format!("Uses the {} copy Hotwire found in {}, without downloading", l.name(), d.display())).clicked() {
                            *pick = Some((l, Some(d.clone())));
                        }
                    }
                    if !have && ui.add_enabled(!busy, egui::Button::new("Other folder...")).on_hover_text(format!("Pick your own {} folder, or an empty folder to install it into", l.name())).clicked() {
                        *pick = Some((l, None));
                    }
                });
            });
            ui.label(RichText::new(l.blurb()).color(DIM));
            let state = if have {
                format!("{} installed in {}", tag.as_deref().unwrap_or("Version unknown,"), root.display())
            } else if let Some(d) = &here {
                format!("Not installed. A copy is on this PC: {}", d.display())
            } else if self.settings.dir_of(l).is_some() {
                format!("Not installed yet. It goes into {}", root.display())
            } else {
                "Not installed".to_string()
            };
            ui.horizontal(|ui| {
                let mv_button = have && !root.starts_with(c::runners_dir());
                path_line(ui, state, if have { GOOD } else { DIM }, mv_button);
                if mv_button && ui.add_enabled(!busy, egui::Button::new(RichText::new("Move to Runners folder").size(12.5)).small()).on_hover_text(format!("Moves it to {}", c::runners_dir().join(l.folder()).display())).clicked() {
                    *mv = Some(l);
                }
            });
            if let Some(t) = Some(l).filter(|_| have).and_then(|l| played::line(&played::own_key(l))) {
                ui.label(RichText::new(t).size(13.0).color(DIM)).on_hover_text(PLAYED_HOVER);
            }
            if let Some(Ok(r)) = port {
                if let Some((i, b)) = r.ranked.iter().enumerate().find(|(_, b)| b.key == l.portwatch_key()) {
                    ui.label(RichText::new(format!("Portwatch VI: #{}  ·  {:.1} / 100  ·  {}  ·  {} testers", i + 1, b.score, b.reached, b.testers)).size(13.0).color(DIM));
                }
            }
        });
        ui.add_space(10.0);
    }

    /// Every runner Portwatch lists, beyond Hotwire's own: installed from its GitHub releases.
    /// `installed`: the ones the player has (shown with Hotwire's own runners), else the
    /// "Not installed" list below them.
    /// Keeps the Other runners a worker thread installed.
    fn take_other_done(&mut self) {
        let mut done: Vec<_> = std::mem::take(&mut self.shared.lock().unwrap().other_done);
        if !done.is_empty() {
            // An update keeps the exe the player chose, if it is still there.
            for (k, new) in done.iter_mut() {
                if let Some(e) = self.others.get(k).and_then(|o| o.exe.clone()) {
                    if new.dir.join(&e).is_file() {
                        new.exe = Some(e);
                    }
                }
            }
            self.others.extend(done);
            ot::save(&self.others);
        }
    }

    /// Once both lists have loaded: which Other runners are new since last time.
    fn mark_new(&mut self) {
        if self.new_keys.is_some() {
            return;
        }
        {
            let s = self.shared.lock().unwrap();
            if s.port.is_none() || s.radar.is_none() {
                return;
            }
        }
        let keys: Vec<String> = self.merged_lists().into_iter().map(|b| b.key).collect();
        self.new_keys = Some(ot::take_new(&keys));
    }

    fn is_new(&self, key: &str) -> bool {
        self.new_keys.as_ref().is_some_and(|n| n.contains(key))
    }

    /// Updates every installed Other runner that has a newer release, one at a time, on a
    /// worker thread. Skips one whose exe is open.
    /// `only`: just this one (by key), because the player asked.
    fn update_others(&mut self, ctx: &egui::Context, only: Option<&str>) {
        self.take_other_done();
        let list: Vec<(String, ot::Installed)> = self.others.iter().filter(|(k, _)| only.is_none_or(|o| o == *k)).map(|(k, i)| (k.clone(), i.clone())).collect();
        if list.is_empty() {
            return;
        }
        let nvidia = self.shared.lock().unwrap().gpu.as_ref().is_none_or(|g| g.nvidia || !g.amd);
        let asked = only.is_some();
        let (sh, ctx2) = (self.shared.clone(), ctx.clone());
        self.shared.lock().unwrap().busy = true;
        thread::spawn(move || {
            let mut updated = Vec::new();
            for (key, i) in list {
                let r = ot::look_up(&i.repo, nvidia, Some(&i));
                sh.lock().unwrap().offers.insert(key.clone(), r.clone());
                if let (true, Err(e)) = (asked, &r) {
                    set_status(&sh, &ctx2, format!("{}: {e}", i.name), Tone::Warn);
                }
                let Ok(Some(o @ ot::Offer::Install { .. })) = r else { continue };
                let ot::Offer::Install { tag, .. } = &o else { continue };
                if *tag == i.tag {
                    if asked {
                        set_status(&sh, &ctx2, format!("{} {tag} stays: there is nothing newer to install.", i.name), Tone::Dim);
                    }
                    continue;
                }
                if ot::in_use(&i) {
                    set_status(&sh, &ctx2, format!("{} {tag} is out. Close {} to update it.", i.name, i.name), Tone::Warn);
                    continue;
                }
                let b = pw::Listed { key, name: i.name.clone(), repo: i.repo.clone(), gpus: String::new(), on_portwatch: false, on_radar: false };
                if install_other(&sh, &ctx2, &b, &o, Some(&i)) {
                    updated.push(format!("{} {tag}", i.name));
                }
            }
            if !updated.is_empty() {
                set_status(&sh, &ctx2, format!("Updated {}.", updated.join(", ")), Tone::Good);
            }
            sh.lock().unwrap().busy = false;
            ctx2.request_repaint();
        });
    }

    /// Looks up an Other runner's newest release and, if Hotwire can, installs it. On a worker thread.
    fn start_other_install(&self, ctx: &egui::Context, b: pw::Listed) {
        let nvidia = self.shared.lock().unwrap().gpu.as_ref().is_none_or(|g| g.nvidia || !g.amd);
        set_status(&self.shared, ctx, format!("Looking up {}...", b.name), Tone::Dim);
        let (sh, ctx2) = (self.shared.clone(), ctx.clone());
        self.shared.lock().unwrap().busy = true;
        thread::spawn(move || {
            let r = ot::look_up(&b.repo, nvidia, None);
            sh.lock().unwrap().offers.insert(b.key.clone(), r.clone());
            match r {
                Ok(Some(o @ ot::Offer::Install { .. })) => {
                    install_other(&sh, &ctx2, &b, &o, None);
                }
                Ok(Some(ot::Offer::Page { why, .. })) => set_status(&sh, &ctx2, format!("{}: {why} Use its download page.", b.name), Tone::Warn),
                Ok(None) => set_status(&sh, &ctx2, format!("{} has no releases to download.", b.name), Tone::Warn),
                Err(e) => set_status(&sh, &ctx2, format!("{}: {e}", b.name), Tone::Warn),
            }
            sh.lock().unwrap().busy = false;
            ctx2.request_repaint();
        });
    }

    /// Portwatch VI's and PortRadar's lists in one, without Hotwire's own runners.
    fn merged_lists(&self) -> Vec<pw::Listed> {
        let s = self.shared.lock().unwrap();
        let ours: Vec<&str> = c::LAYERS.iter().map(|l| l.portwatch_key()).collect();
        let our_repos: Vec<&str> = c::LAYERS.iter().map(|l| l.repo()).collect();
        catalog::adjust(ot::merge(
            s.port.as_ref().and_then(|p| p.as_ref().ok()).map(|r| r.listed.as_slice()).unwrap_or(&[]),
            s.radar.as_ref().and_then(|r| r.as_ref().ok()).map(|r| r.as_slice()).unwrap_or(&[]),
        ))
        .into_iter()
        .filter(|b| !ours.contains(&b.key.as_str()) && !our_repos.iter().any(|r| r.eq_ignore_ascii_case(&b.repo)))
        .collect()
    }

    /// For the Welcome page: (best for this graphics card, the rest). Best: made for the card
    /// (or no card listed), not known to be undownloadable, and 85 or more on Portwatch VI.
    fn welcome_split(&self, all: &[pw::Listed]) -> (Vec<pw::Listed>, Vec<pw::Listed>) {
        let s = self.shared.lock().unwrap();
        let amd_only = s.gpu.as_ref().is_some_and(|g| g.amd && !g.nvidia);
        let ranked: &[pw::Build] = s.port.as_ref().and_then(|p| p.as_ref().ok()).map(|r| r.ranked.as_slice()).unwrap_or(&[]);
        let score = |k: &str| ranked.iter().find(|r| r.key == k).map_or(0.0, |r| r.score);
        let fits = |b: &pw::Listed| {
            !matches!(s.offers.get(&b.key), Some(Err(_)) | Some(Ok(None)) | Some(Ok(Some(ot::Offer::Page { .. }))))
                && (b.gpus.is_empty() || b.gpus.contains(if amd_only { "AMD" } else { "NVIDIA" }))
        };
        let (mut best, mut more): (Vec<pw::Listed>, Vec<pw::Listed>) = all.iter().cloned().partition(|b| fits(b) && score(&b.key) >= 85.0);
        best.sort_by(|a, b| score(&b.key).total_cmp(&score(&a.key)));
        more.sort_by(|a, b| fits(b).cmp(&fits(a)).then(score(&b.key).total_cmp(&score(&a.key))).then(a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase())));
        (best, more)
    }

    /// Returns how many cards it showed.
    fn others_section(&mut self, ui: &mut egui::Ui, busy: bool, which: Which) -> usize {
        let ctx = ui.ctx().clone();
        self.take_other_done();
        self.mark_new();
        let (port, radar, offers) = {
            let s = self.shared.lock().unwrap();
            (s.port.clone(), s.radar.clone(), s.offers.clone())
        };
        let both = catalog::adjust(ot::merge(
            port.as_ref().and_then(|p| p.as_ref().ok()).map(|r| r.listed.as_slice()).unwrap_or(&[]),
            radar.as_ref().and_then(|r| r.as_ref().ok()).map(|r| r.as_slice()).unwrap_or(&[]),
        ));
        let listed: Vec<pw::Listed> = if which == Which::Mine {
            let mut v: Vec<pw::Listed> = self
                .others
                .iter()
                .map(|(k, i)| match both.iter().find(|b| &b.key == k) {
                    Some(b) => b.clone(),
                    None => pw::Listed { key: k.clone(), name: i.name.clone(), repo: i.repo.clone(), gpus: String::new(), on_portwatch: false, on_radar: false },
                })
                .collect();
            v.sort_by_key(|l| l.name.to_ascii_lowercase());
            v
        } else if which == Which::Best {
            self.welcome_split(&self.merged_lists()).0
        } else {
            if let Some(Err(e)) = &port {
                ui.label(RichText::new(format!("Couldn't load Portwatch VI's list: {e}")).size(13.0).color(WARN));
            }
            if let Some(Err(e)) = &radar {
                ui.label(RichText::new(format!("Couldn't load PortRadar's list: {e}")).size(13.0).color(WARN));
            }
            if port.is_none() || radar.is_none() {
                ui.label(RichText::new("Loading the lists...").color(DIM));
                if both.is_empty() {
                    return 0;
                }
            }
            if which == Which::More {
                self.welcome_split(&self.merged_lists()).1
            } else {
                let mut v: Vec<pw::Listed> = both.iter().filter(|b| !self.others.contains_key(&b.key) && matches_search(&self.search, &b.name, &b.repo)).cloned().collect();
                v.sort_by_key(|b| !self.is_new(&b.key));
                v
            }
        };
        let ranked: Vec<pw::Build> = port.as_ref().and_then(|p| p.as_ref().ok()).map(|r| r.ranked.clone()).unwrap_or_default();
        let ours: Vec<&str> = c::LAYERS.iter().map(|l| l.portwatch_key()).collect();
        let our_repos: Vec<&str> = c::LAYERS.iter().map(|l| l.repo()).collect();
        enum Act {
            LookUp(pw::Listed),
            Install(pw::Listed, ot::Offer),
            Play(String),
            Use(String),
            ChooseExe(String),
            Folder(String),
            Remove(String),
            Page(String),
            Move(String),
            Versions(String),
        }
        let mut act: Option<Act> = None;
        let mut shown = 0;
        for b in listed.iter().filter(|b| !ours.contains(&b.key.as_str()) && !our_repos.iter().any(|r| r.eq_ignore_ascii_case(&b.repo))) {
            shown += 1;
            let inst = self.others.get(&b.key).cloned();
            let offer = offers.get(&b.key).cloned();
            let cur = inst.is_some() && self.settings.other.as_deref() == Some(b.key.as_str());
            card_frame(ui, cur, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&b.name).font(semi(17.0)));
                    if !b.gpus.is_empty() {
                        gpu_chips(ui, &b.gpus.split(" · ").collect::<Vec<_>>());
                    }
                    if which == Which::Best {
                        badge(ui, "Best for your card", Badge::Ok);
                    }
                    if inst.is_none() && self.is_new(&b.key) {
                        badge(ui, "New", Badge::Ok).on_hover_text("New on Portwatch VI or PortRadar since you last looked");
                    }
                    if let Some(i) = &inst {
                        if i.want.pin.is_some() {
                            badge(ui, "No updates", Badge::Wait).on_hover_text(format!("It stays on {}. Versions changes that.", i.tag));
                        } else if i.want.test {
                            badge(ui, "Test builds", Badge::Wait).on_hover_text("It gets the newest test build. Versions changes that.");
                        }
                    }
                    if matches!(offer, Some(Err(_))) && inst.is_none() {
                        badge(ui, "Not available", Badge::Warn);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("GitHub").on_hover_text(format!("github.com/{}", b.repo)).clicked() {
                            act = Some(Act::Page(format!("https://github.com/{}", b.repo)));
                        }
                        let big = |t: &str| egui::Button::new(RichText::new(t).font(semi(14.0)).color(Color32::from_rgb(20, 10, 16))).fill(ACCENT).stroke(Stroke::NONE).min_size(Vec2::new(72.0, 30.0));
                        match &inst {
                            Some(i) => {
                                if cur {
                                    badge(ui, "✓  In use", Badge::Ok);
                                } else if ui.add_enabled(!busy, big("Use")).on_hover_text(format!("Switches to {}: Home starts it", b.name)).clicked() {
                                    act = Some(Act::Use(b.key.clone()));
                                }
                                if i.exe.is_some() {
                                    if ui.add_enabled(!busy, egui::Button::new("Play")).on_hover_text(format!("Starts {}", i.dir.join(i.exe.clone().unwrap_or_default()).display())).clicked() {
                                        act = Some(Act::Play(b.key.clone()));
                                    }
                                } else if ui.add_enabled(!busy, egui::Button::new("Choose exe...")).on_hover_text("Pick which exe Play starts").clicked() {
                                    act = Some(Act::ChooseExe(b.key.clone()));
                                }
                                if let Some(Ok(Some(o @ ot::Offer::Install { tag, .. }))) = &offer {
                                    if *tag != i.tag && ui.add_enabled(!busy, egui::Button::new(format!("Update to {tag}"))).clicked() {
                                        act = Some(Act::Install(b.clone(), o.clone()));
                                    }
                                }
                                if ui.add_enabled(!busy, egui::Button::new("Remove")).on_hover_text("Takes it off your runners. Its files stay where they are.").clicked() {
                                    act = Some(Act::Remove(b.key.clone()));
                                }
                                if ui.button("Versions").on_hover_text("Install another version, get test builds, or stay on the version you have").clicked() {
                                    act = Some(Act::Versions(b.key.clone()));
                                }
                                if ui.button("⋯").on_hover_text("Open its folder, or choose which exe Play starts").clicked() {
                                    act = Some(Act::Folder(b.key.clone()));
                                }
                            }
                            None => match &offer {
                                Some(Ok(Some(ot::Offer::Page { .. }))) => {
                                    if ui.add(big("Download page")).clicked() {
                                        act = Some(Act::Page(format!("https://github.com/{}/releases", b.repo)));
                                    }
                                }
                                Some(Ok(Some(o @ ot::Offer::Install { .. }))) => {
                                    if ui.add_enabled(!busy, big("Install")).on_hover_text(NOT_CHECKED).clicked() {
                                        act = Some(Act::Install(b.clone(), o.clone()));
                                    }
                                }
                                Some(Ok(None)) | Some(Err(_)) => {}
                                None => {
                                    if ui.add_enabled(!busy, big("Install")).on_hover_text(format!("Looks up {}'s newest release, then downloads it into {}\n\n{NOT_CHECKED}", b.name, ot::folder_for(&b.name).display())).clicked() {
                                        act = Some(Act::LookUp(b.clone()));
                                    }
                                }
                            },
                        }
                    });
                });
                ui.label(RichText::new(format!("github.com/{}", b.repo)).size(13.0).color(DIM));
                let line = match (&inst, &offer) {
                    (Some(i), _) => Some((format!("{} installed in {}", i.tag, i.dir.display()), GOOD)),
                    (None, Some(Err(e))) => Some((e.clone(), WARN)),
                    (None, Some(Ok(None))) => Some(("It has no releases to download.".to_string(), WARN)),
                    (None, Some(Ok(Some(ot::Offer::Page { tag, why })))) => Some((format!("{tag}: {why}"), DIM)),
                    _ => None,
                };
                if let Some((t, col)) = line {
                    ui.horizontal(|ui| {
                        let mv_button = inst.as_ref().is_some_and(|i| !i.dir.starts_with(c::runners_dir()));
                        path_line(ui, t, col, mv_button);
                        if let Some(i) = &inst {
                            if mv_button && ui.add_enabled(!busy, egui::Button::new(RichText::new("Move to Runners folder").size(12.5)).small()).on_hover_text(format!("Moves it to {}", ot::folder_for(&i.name).display())).clicked() {
                                act = Some(Act::Move(b.key.clone()));
                            }
                        }
                    });
                }
                if let Some(t) = inst.as_ref().and_then(|_| played::line(&b.key)) {
                    ui.label(RichText::new(t).size(13.0).color(DIM)).on_hover_text(PLAYED_HOVER);
                }
                if let Some((n, r)) = ranked.iter().enumerate().find(|(_, r)| r.key == b.key) {
                    ui.label(RichText::new(format!("Portwatch VI: #{}  ·  {:.1} / 100  ·  {}  ·  {} testers", n + 1, r.score, r.reached, r.testers)).size(13.0).color(DIM));
                } else if b.on_radar && !b.on_portwatch {
                    ui.label(RichText::new("Listed on PortRadar. No test reports on Portwatch VI yet.").size(13.0).color(DIM));
                } else if catalog::is_added(&b.key) {
                    ui.label(RichText::new("On Hotwire's runner list. No test reports on Portwatch VI yet.").size(13.0).color(DIM));
                }
            });
            ui.add_space(8.0);
        }
        let Some(act) = act else { return shown };
        match act {
            Act::Page(url) => c::open_url(&url),
            Act::LookUp(b) => self.start_other_install(&ctx, b),
            Act::Install(b, o) => {
                let i = self.others.get(&b.key).cloned();
                let (sh, ctx2) = (self.shared.clone(), ctx.clone());
                self.shared.lock().unwrap().busy = true;
                thread::spawn(move || {
                    install_other(&sh, &ctx2, &b, &o, i.as_ref());
                    sh.lock().unwrap().busy = false;
                    ctx2.request_repaint();
                });
            }
            Act::Play(key) => self.play_other(&ctx, &key),
            Act::Use(key) => self.use_other(&ctx, &key),
            Act::ChooseExe(key) => self.choose_other_exe(&key),
            Act::Folder(key) => {
                let Some(i) = self.others.get(&key).cloned() else { return shown };
                let r = dialog::message()
                    .set_title(&i.name)
                    .set_description(format!(
                        "{} {} is in\n{}",
                        i.name,
                        i.tag,
                        i.dir.display()
                    ))
                    .set_buttons(rfd::MessageButtons::YesNoCancelCustom("Open folder".into(), "Choose exe...".into(), "Cancel".into()))
                    .show();
                match r {
                    rfd::MessageDialogResult::Custom(s) if s == "Open folder" => c::open_path(&i.dir),
                    rfd::MessageDialogResult::Custom(s) if s == "Choose exe..." => self.choose_other_exe(&key),
                    _ => {}
                }
            }
            Act::Remove(key) => self.remove_other(&ctx, &key),
            Act::Versions(key) => self.open_versions(&ctx, key),
            Act::Move(key) => {
                let Some(i) = self.others.get(&key).cloned() else { return shown };
                let to = ot::folder_for(&i.name);
                if ot::in_use(&i) {
                    move_failed(&format!("{} is open. Close it first.", i.name));
                } else if self.confirm_move(&i.name, &i.dir, &to) {
                    match c::move_folder(&i.dir, &to) {
                        Ok(()) => {
                            if let Some(o) = self.others.get_mut(&key) {
                                o.dir = to.clone();
                            }
                            ot::save(&self.others);
                            // Hotwire 1.3's "Other runners" folder goes once it is empty.
                            let _ = std::fs::remove_dir(c::exe_dir().join("Other runners"));
                            set_status(&self.shared, &ctx, format!("Moved {} to {}.", i.name, to.display()), Tone::Good);
                        }
                        Err(e) => move_failed(&e),
                    }
                }
            }
        }
        shown
    }

    fn open_versions(&mut self, ctx: &egui::Context, key: String) {
        let Some(i) = self.others.get(&key) else { return };
        let nvidia = self.shared.lock().unwrap().gpu.as_ref().is_none_or(|g| g.nvidia || !g.amd);
        let (sh, ctx, repo, k) = (self.shared.clone(), ctx.clone(), i.repo.clone(), key.clone());
        self.shared.lock().unwrap().versions = None;
        self.show_versions = Some(key);
        thread::spawn(move || {
            let r = ot::versions(&repo, nvidia);
            sh.lock().unwrap().versions = Some((k, r));
            ctx.request_repaint();
        });
    }

    /// An Other runner's releases, each with Install, and which ones it follows.
    fn versions_window(&mut self, ctx: &egui::Context) {
        let Some(key) = self.show_versions.clone() else { return };
        let Some(i) = self.others.get(&key).cloned() else {
            self.show_versions = None;
            return;
        };
        let busy = self.busy();
        let list = self.shared.lock().unwrap().versions.clone().filter(|(k, _)| *k == key).map(|(_, r)| r);
        let mut want = i.want.clone();
        let mut install: Option<ot::Offer> = None;
        let mut close = false;
        let m = egui::Modal::new(egui::Id::unique("versions")).show(ctx, |ui| {
            ui.set_width(560.0);
            ui.label(RichText::new(format!("{} versions", i.name)).font(semi(19.0)));
            ui.label(RichText::new(format!("You have {}.", i.tag)).color(DIM));
            ui.add_space(8.0);
            ui.add_enabled_ui(!busy, |ui| {
                if ui.radio(i.want.pin.is_none() && !i.want.test, "Newest stable version").clicked() {
                    want = ot::Want::default();
                }
                if ui.radio(i.want.pin.is_none() && i.want.test, "Newest test build").on_hover_text("Also pre-releases: the newest build there is. Test builds may have problems.").clicked() {
                    want = ot::Want { test: true, pin: None };
                }
                if ui.radio(i.want.pin.is_some(), format!("Stay on {}", i.tag)).on_hover_text("No updates until you pick one of the others").clicked() {
                    want.pin = Some(i.tag.clone());
                }
            });
            ui.add_space(8.0);
            egui::ScrollArea::vertical().max_height(320.0).auto_shrink([false, true]).show(ui, |ui| match &list {
                None => {
                    ui.label(RichText::new("Loading the versions...").color(DIM));
                }
                Some(Err(e)) => {
                    ui.label(RichText::new(e).color(WARN));
                }
                Some(Ok(v)) if v.is_empty() => {
                    ui.label(RichText::new("It has no releases.").color(DIM));
                }
                Some(Ok(v)) => {
                    for r in v {
                        ui.horizontal(|ui| {
                            ui.set_min_height(32.0);
                            ui.label(RichText::new(&r.tag).font(semi(14.5)));
                            ui.label(RichText::new(&r.date).size(13.0).color(DIM));
                            if r.test {
                                badge(ui, "Test build", Badge::Wait);
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.add_space(10.0);
                                if r.tag == i.tag {
                                    badge(ui, "✓  Installed", Badge::Ok);
                                } else if let Some(o) = &r.offer {
                                    if ui.add_enabled(!busy, egui::Button::new("Install")).on_hover_text(format!("Installs {} and stays on it, without updates", r.tag)).clicked() {
                                        install = Some(o.clone());
                                    }
                                } else {
                                    ui.label(RichText::new("No Windows zip or exe").size(13.0).color(DIM));
                                }
                            });
                        });
                    }
                }
            });
            ui.add_space(8.0);
            ui.label(RichText::new("A version you install from this list stays until you pick newest stable or newest test build. Files that only the version you have now uses are left in the folder.").size(13.0).color(DIM));
            ui.add_space(8.0);
            if ui.button("Close").clicked() {
                close = true;
            }
        });
        if close || m.should_close() {
            self.show_versions = None;
        }
        if let Some(o) = install {
            let ot::Offer::Install { tag, .. } = &o else { return };
            self.show_versions = None;
            if ot::in_use(&i) {
                set_status(&self.shared, ctx, format!("Close {} before installing {tag}.", i.name), Tone::Warn);
                return;
            }
            let was = ot::Installed { want: ot::Want { test: i.want.test, pin: Some(tag.clone()) }, ..i.clone() };
            let b = pw::Listed { key, name: i.name, repo: i.repo, gpus: String::new(), on_portwatch: false, on_radar: false };
            let (sh, ctx2) = (self.shared.clone(), ctx.clone());
            self.shared.lock().unwrap().busy = true;
            thread::spawn(move || {
                if install_other(&sh, &ctx2, &b, &o, Some(&was)) {
                    // So the card doesn't offer to update away from the version just picked.
                    sh.lock().unwrap().offers.insert(b.key.clone(), Ok(Some(o)));
                }
                sh.lock().unwrap().busy = false;
                ctx2.request_repaint();
            });
        } else if want != i.want {
            if let Some(o) = self.others.get_mut(&key) {
                o.want = want.clone();
            }
            ot::save(&self.others);
            if want.pin.is_none() {
                self.show_versions = None;
                set_status(&self.shared, ctx, format!("Looking for {}'s newest {}...", i.name, if want.test { "test build" } else { "stable version" }), Tone::Dim);
                self.update_others(ctx, Some(&key));
            } else {
                // No "Update to" button on its card any more.
                self.shared.lock().unwrap().offers.remove(&key);
            }
        }
    }

    fn choose_other_exe(&mut self, key: &str) {
        let Some(i) = self.others.get_mut(key) else { return };
        let Some(p) = dialog::file().set_title(format!("Which exe starts {}?", i.name)).set_directory(&i.dir).add_filter("Programs", &["exe", "cmd", "bat"]).pick_file() else {
            return;
        };
        match p.strip_prefix(&i.dir) {
            Ok(rel) => {
                i.exe = Some(rel.to_path_buf());
                ot::save(&self.others);
            }
            Err(_) => {
                dialog::message().set_title("Hotwire").set_description(format!("Pick an exe inside {}.", i.dir.display())).show();
            }
        }
    }

    fn remove_other(&mut self, ctx: &egui::Context, key: &str) {
        let Some(i) = self.others.get(key).cloned() else { return };
        let r = dialog::message()
            .set_title("Hotwire")
            .set_description(format!(
                "Remove {} from your runners?\n\nNo files are deleted: it stays in\n{}\n\nIt goes back to the Not installed list, and installing it again uses the same folder.",
                i.name,
                i.dir.display()
            ))
            .set_buttons(rfd::MessageButtons::YesNo)
            .show();
        if r != rfd::MessageDialogResult::Yes {
            return;
        }
        self.others.remove(key);
        ot::save(&self.others);
        if self.settings.other.as_deref() == Some(key) {
            self.settings.other = None;
            self.settings.save();
        }
        set_status(&self.shared, ctx, format!("Removed {} from your runners. Its files are still in {}.", i.name, i.dir.display()), Tone::Dim);
    }

    // ---------- Release notes
    fn notes_page(&mut self, ui: &mut egui::Ui) {
        if let Some((key, i)) = self.other() {
            self.other_notes_page(ui, &key, &i);
            return;
        }
        let ctx = ui.ctx().clone();
        let (rels, busy) = {
            let s = self.shared.lock().unwrap();
            (s.releases.clone(), s.busy)
        };
        let installed = self.info.tag.clone();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.set_max_width(820.0);
            page_title(ui, "Release notes", &format!("What changed in {}, newest first, from its releases on GitHub.", ln()));
            ui.horizontal(|ui| {
                let repo = c::layer().repo();
                if ui.link(format!("{repo} releases")).clicked() {
                    c::open_url(&format!("https://github.com/{repo}/releases"));
                }
                if ui.add_enabled(!busy, egui::Button::new("↻  Reload")).clicked() {
                    self.load_notes(&ctx);
                }
            });
            ui.add_space(10.0);
            if rels.is_empty() {
                ui.label(RichText::new("Loading the releases...").color(DIM));
            }
            // The newest release is a test build the player doesn't get: offer it.
            let ch = c::channel(&self.settings.channel);
            if let Some(r) = rels.first().filter(|r| r.pre && !ch.pre && installed.as_deref() != Some(r.tag.as_str())) {
                card_frame(ui, false, |ui| {
                    ui.label(RichText::new(format!("{} is a test build. You get the stable builds now.", r.tag)).color(FG));
                    ui.label(RichText::new("Test builds may have problems. If one does, Settings → Updates → Restore previous version puts your build back.").size(13.0).color(DIM));
                    ui.add_space(6.0);
                    let b = ui.add_enabled(!busy, egui::Button::new("Get test builds"));
                    if b.on_hover_text(format!("Installs {} now, and from then on the newest test build. Settings → Updates → Build takes you back to stable.", r.tag)).on_disabled_hover_text("Wait until Hotwire is done.").clicked() {
                        self.settings.set_test(c::layer(), true);
                        self.settings.save();
                        self.start_update(&ctx, false);
                    }
                });
                ui.add_space(8.0);
            }
            rel_cards(ui, &rels, installed.as_deref());
            ui.add_space(20.0);
        });
    }

    // ---------- Saves
    fn saves_page(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let busy = self.busy();
        let l = c::layer();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.set_max_width(820.0);
            if let Some((_, i)) = self.other() {
                page_title(ui, "Saves", &format!("{}'s saves.", i.name));
                card(ui, &format!("{} keeps its saves itself", i.name), |ui| {
                    ui.label(RichText::new(i.dir.display().to_string()).font(mono(13.0)));
                    ui.label(RichText::new(format!("{} chooses where its saves and settings go: often in its own folder. Hotwire doesn't copy them.", i.name)).size(13.0).color(DIM));
                    if ui.button("Open folder").clicked() {
                        c::open_path(&i.dir);
                    }
                });
                return;
            }
            page_title(ui, "Saves", &format!("{}'s saves, and the saves of your other runners.", ln()));
            if let Some((text, tone)) = &self.saves_note {
                ui.label(RichText::new(text).color(tone.color()));
                ui.add_space(8.0);
            }
            if !l.hotwire_starts() {
                card(ui, &format!("{} keeps its saves itself", ln()), |ui| {
                    let d = c::own_data_dir(l);
                    ui.label(RichText::new(d.display().to_string()).font(mono(13.0)));
                    ui.label(RichText::new(format!("{} chooses where its saves and settings go, and keeps its own save profiles. Hotwire doesn't copy them.", ln())).size(13.0).color(DIM));
                    if ui.add_enabled(d.is_dir(), egui::Button::new("Open folder")).clicked() {
                        c::open_path(&d);
                    }
                });
                return;
            }
            card(ui, &format!("{} saves", ln()), |ui| {
                let s = self.info.saves.clone();
                let text = match s.newest {
                    Some(t) => format!("Last saved {}  ·  {} files", c::ago(t), s.files),
                    None => "No saves in this folder yet.".into(),
                };
                ui.label(RichText::new(text).color(if s.newest.is_some() { FG } else { WARN }));
                ui.label(
                    RichText::new("Kept in data\\ in the runner's folder: updates never touch them. Save files that get replaced when you copy saves in are backed up first.")
                        .size(13.0)
                        .color(DIM),
                );
                ui.horizontal(|ui| {
                    if ui.add_enabled(!busy && self.info.have, egui::Button::new("Import saves from a folder...")).clicked() {
                        self.import_saves_pick(&ctx);
                    }
                    if ui.add_enabled(s.dir.is_some(), egui::Button::new("Open saves folder")).clicked() {
                        if let Some(d) = &s.dir {
                            c::open_path(d);
                        }
                    }
                    if ui.button("Open save backups").clicked() {
                        c::open_path(std::path::Path::new(&c::save_backup_root_display()));
                    }
                });
            });
            ui.add_space(12.0);
            let mut back: Option<c::SaveCopy> = None;
            card(ui, "Save copies", |ui| {
                if ui.checkbox(&mut self.settings.save_copies, "Copy the saves before each start and update").changed() {
                    self.settings.save();
                }
                ui.label(RichText::new("Hotwire keeps the 10 newest copies, and makes one only when something has changed.").size(13.0).color(DIM));
                for (n, k) in self.info.copies.iter().enumerate() {
                    ui.push_id(n, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(c::ago(std::time::UNIX_EPOCH + Duration::from_secs(k.when))).font(semi(14.5)));
                            ui.label(RichText::new(format!("{}  ·  {} files  ·  {}", k.why, k.files, size_text(k.bytes))).size(13.0).color(DIM));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.add_enabled(!busy && self.info.have, egui::Button::new("Go back to this")).clicked() {
                                    back = Some(k.clone());
                                }
                            });
                        });
                    });
                }
                if self.info.copies.is_empty() {
                    ui.label(RichText::new("No copies yet.").color(DIM));
                }
                ui.horizontal(|ui| {
                    if ui.add_enabled(!busy && self.info.saves.newest.is_some(), egui::Button::new("Copy now")).clicked() {
                        match c::copy_saves(l, &self.root(), "copied by you") {
                            Ok(true) => self.saves_done(&ctx, "✓  Copied your saves.", Tone::Good),
                            Ok(false) => self.saves_done(&ctx, "The newest copy already has these saves.", Tone::Dim),
                            Err(e) => self.saves_done(&ctx, format!("Couldn't copy the saves: {e}"), Tone::Bad),
                        }
                        self.refresh_info();
                    }
                    if ui.add_enabled(!self.info.copies.is_empty(), egui::Button::new("Open copies folder")).clicked() {
                        c::open_path(&c::save_copy_dir(l));
                    }
                });
            });
            if let Some(k) = back {
                let r = dialog::message()
                    .set_title("Hotwire: your saves")
                    .set_description(format!(
                        "Go back to {}'s saves from {}?\n\nThey replace the saves you have now, which are copied first, so you can come back to them. {}'s F10 settings are kept.",
                        ln(),
                        c::ago(std::time::UNIX_EPOCH + Duration::from_secs(k.when)),
                        ln()
                    ))
                    .set_buttons(rfd::MessageButtons::YesNo)
                    .show();
                if r == rfd::MessageDialogResult::Yes {
                    match c::restore_save_copy(l, &self.root(), &k) {
                        Ok(()) => self.saves_done(&ctx, "✓  Your older saves are back.", Tone::Good),
                        Err(e) => self.saves_done(&ctx, format!("Couldn't put the saves back: {e}"), Tone::Bad),
                    }
                    self.refresh_info();
                }
            }
            ui.add_space(12.0);
            let mut copy_from = None;
            card(ui, "Your other runners", |ui| {
                let mut any = false;
                for other in c::LAYERS.into_iter().filter(|o| *o != l && o.hotwire_starts()) {
                    let Some(dir) = self.settings.dir_of(other).cloned() else { continue };
                    let s = c::saves_summary(&dir);
                    let Some(t) = s.newest else { continue };
                    any = true;
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(other.name()).font(semi(14.5)));
                        ui.label(RichText::new(format!("Last saved {}  ·  {} files", c::ago(t), s.files)).size(13.0).color(DIM));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.add_enabled(!busy && self.info.have, egui::Button::new(format!("Copy into {}", ln()))).clicked() {
                                copy_from = Some((other, dir.clone()));
                            }
                        });
                    });
                    ui.label(RichText::new(dir.display().to_string()).font(mono(12.0)).color(DIM));
                    ui.add_space(8.0);
                }
                if !any {
                    ui.label(RichText::new("None of your other runners has saves yet.").color(DIM));
                }
            });
            if let Some((other, dir)) = copy_from {
                let r = dialog::message()
                    .set_title("Hotwire: your saves")
                    .set_description(format!(
                        "Copy {}'s saves into {}?\n\nSave files they replace are backed up first, and {}'s F10 settings are kept.",
                        other.name(),
                        ln(),
                        ln()
                    ))
                    .set_buttons(rfd::MessageButtons::YesNo)
                    .show();
                if r == rfd::MessageDialogResult::Yes {
                    self.import_saves_from(&ctx, &dir);
                }
            }
            ui.add_space(20.0);
        });
    }

    // ---------- Mods
    fn mods_page(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let running = self.shared.lock().unwrap().running;
        let l = c::layer();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.set_max_width(820.0);
            if let Some((_, i)) = self.other() {
                page_title(ui, "Mods", &format!("Mods for {}.", i.name));
                card(ui, "", |ui| {
                    ui.label(format!("{} handles mods itself: see its own launcher and README.", i.name));
                    if ui.button("Open folder").clicked() {
                        c::open_path(&i.dir);
                    }
                });
                return;
            }
            page_title(ui, "Mods", &format!("{} loads the .dll and .asi mods in its mods folder when the game starts.", ln()));
            if !l.hotwire_starts() {
                card(ui, "", |ui| {
                    ui.label(format!("{} handles mods itself: see its own launcher and README.", ln()));
                });
                return;
            }
            let dir = self.root().join("mods");
            let mods = c::list_mods(&dir);
            card(ui, "Mods folder", |ui| {
                ui.label(RichText::new(dir.display().to_string()).font(mono(13.0)));
                ui.label(RichText::new("Only add mods you trust: a mod runs inside the game, with the same rights as the game. A ViceHook.dll in this folder loads the .asi plugins next to it itself.").size(13.0).color(WARN));
                ui.horizontal(|ui| {
                    if ui.add_enabled(self.info.have && !running, egui::Button::new("Add mod...")).on_disabled_hover_text(format!("Install {0} first, or close {0}", ln())).clicked() {
                        self.add_mods(&ctx, &dir);
                    }
                    if ui.button("Open folder").clicked() {
                        let _ = std::fs::create_dir_all(&dir);
                        c::open_path(&dir);
                    }
                });
            });
            ui.add_space(12.0);
            card(ui, &format!("{} mod{}", mods.len(), if mods.len() == 1 { "" } else { "s" }), |ui| {
                if mods.is_empty() {
                    ui.label(RichText::new("No mods yet.").color(DIM));
                }
                for m in &mods {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(Vec2::new(10.0, 22.0), egui::Sense::hover());
                        ui.painter().circle_filled(r.center(), 3.5, if m.on { GOOD } else { DIM });
                        ui.label(RichText::new(&m.name).font(mono(13.5)).color(if m.on { FG } else { DIM }));
                        ui.label(RichText::new(size_text(m.size)).size(13.0).color(DIM));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let label = if m.on { "Turn off" } else { "Turn on" };
                            if ui.add_enabled(!running, egui::Button::new(label)).on_disabled_hover_text(format!("Close {} first", ln())).clicked() {
                                match c::toggle_mod(&dir, m) {
                                    Ok(()) => set_status(&self.shared, &ctx, format!("{} {}", m.name, if m.on { "is off" } else { "is on" }), Tone::Dim),
                                    Err(e) => set_status(&self.shared, &ctx, format!("Couldn't change {}: {e}", m.name), Tone::Bad),
                                }
                            }
                        });
                    });
                }
                if !mods.is_empty() {
                    ui.add_space(4.0);
                    ui.label(RichText::new("A mod that is off gets .off added to its name, so the game skips it.").size(13.0).color(DIM));
                }
            });
            ui.add_space(20.0);
        });
    }

    fn add_mods(&mut self, ctx: &egui::Context, dir: &std::path::Path) {
        let Some(files) = dialog::file().set_title("Choose the mod (.dll or .asi)").add_filter("Mods", &["dll", "asi"]).pick_files() else { return };
        let mut added = 0;
        for f in files {
            let Some(name) = f.file_name() else { continue };
            let to = dir.join(name);
            if to.exists() {
                let r = dialog::message()
                    .set_title("Hotwire")
                    .set_description(format!("{} is already in the mods folder. Replace it?", name.to_string_lossy()))
                    .set_buttons(rfd::MessageButtons::YesNo)
                    .show();
                if r != rfd::MessageDialogResult::Yes {
                    continue;
                }
            }
            match std::fs::create_dir_all(dir).and_then(|_| std::fs::copy(&f, &to)) {
                Ok(_) => added += 1,
                Err(e) => {
                    set_status(&self.shared, ctx, format!("Couldn't add {}: {e}", name.to_string_lossy()), Tone::Bad);
                    return;
                }
            }
        }
        if added > 0 {
            set_status(&self.shared, ctx, format!("✓  Added {added} mod{}. It loads at the next start.", if added == 1 { "" } else { "s" }), Tone::Good);
        }
    }

    // ---------- Port status
    fn status_page(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let busy = self.busy();
        self.take_other_done();
        self.ask_runners(&ctx);
        let (port, loading, offers) = {
            let s = self.shared.lock().unwrap();
            (s.port.clone(), s.port_loading, s.offers.clone())
        };
        let mut pick = None;
        // An Other runner to install, or to start (by Portwatch key).
        let mut get_other: Option<pw::Listed> = None;
        let mut play_other: Option<String> = None;
        let mut use_other: Option<String> = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.set_max_width(860.0);
            page_title(ui, "Port status", "How far each runner has got, from player test reports on Portwatch VI.");
            self.busy_line(ui);
            ui.horizontal(|ui| {
                if ui.link("portwatch-vi.xyz").clicked() {
                    c::open_url(pw::SITE);
                }
                if ui.add_enabled(!loading, egui::Button::new(if loading { "Loading..." } else { "↻  Reload" })).clicked() {
                    self.load_port(&ctx, true);
                }
            });
            ui.add_space(10.0);
            match &port {
                None => {
                    ui.label(RichText::new("Loading...").color(DIM));
                }
                Some(Err(e)) => {
                    ui.label(RichText::new(format!("Couldn't load Portwatch VI's data: {e}")).color(WARN));
                }
                Some(Ok(r)) => {
                    let when = r.updated.get(..16).map(|s| s.replace('T', " ") + " UTC").unwrap_or_default();
                    ui.label(RichText::new(format!("Updated {when}  ·  {} testers  ·  {} reports", r.testers, r.reports)).color(DIM));
                    if !r.reference.is_empty() {
                        ui.label(RichText::new(format!("Scores are measured on {}: on your PC they differ.", r.reference)).size(13.0).color(DIM));
                    }
                    ui.add_space(10.0);
                    for (i, b) in r.ranked.iter().take(15).enumerate() {
                        let ours = c::LAYERS.into_iter().find(|l| l.portwatch_key() == b.key);
                        let cur = match ours {
                            Some(l) => self.using(l),
                            None => self.other().is_some_and(|(k, _)| k == b.key),
                        };
                        card_frame(ui, cur, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(format!("#{}", i + 1)).font(semi(18.0)).color(DIM));
                                ui.label(RichText::new(&b.name).font(semi(17.0)));
                                let installed = ours.is_none() && b.repo.is_some() && self.others.contains_key(&b.key);
                                if ours.is_some() {
                                    badge(ui, "In Hotwire", Badge::Ok);
                                } else if installed {
                                    badge(ui, "Installed", Badge::Ok);
                                }
                                gpu_chips(ui, &b.vendors.iter().map(String::as_str).collect::<Vec<_>>());
                                // Right to left: the action sits at the far right, the score just before it.
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if let Some(l) = ours {
                                        let have = c::is_folder(l, &self.settings.root_of(l));
                                        if !cur && ui.add_enabled(!busy && (have || !c::is_gone(l)), egui::Button::new(if have { "Use" } else { "Install" })).clicked() {
                                            pick = Some(l);
                                        }
                                    } else if let Some(repo) = &b.repo {
                                        if let Some(i) = self.others.get(&b.key) {
                                            if !cur && ui.add_enabled(!busy, egui::Button::new("Use")).clicked() {
                                                use_other = Some(b.key.clone());
                                            }
                                            if i.exe.is_some() && ui.add_enabled(!busy, egui::Button::new("Play")).clicked() {
                                                play_other = Some(b.key.clone());
                                            }
                                        } else {
                                            match offers.get(&b.key) {
                                                Some(Ok(Some(ot::Offer::Page { .. }))) => {
                                                    if ui.button("Download page").clicked() {
                                                        c::open_url(&format!("https://github.com/{repo}/releases"));
                                                    }
                                                }
                                                Some(Err(_)) | Some(Ok(None)) => {
                                                    badge(ui, "Not available", Badge::Warn);
                                                }
                                                _ => {
                                                    if ui.add_enabled(!busy, egui::Button::new("Install")).on_hover_text(format!("Looks up {}'s newest release on GitHub and installs it into {}\n\n{NOT_CHECKED}", b.name, ot::folder_for(&b.name).display())).clicked() {
                                                        get_other = Some(pw::Listed { key: b.key.clone(), name: b.name.clone(), repo: repo.clone(), gpus: String::new(), on_portwatch: true, on_radar: false });
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    ui.label(RichText::new(format!("{:.1}", b.score)).font(semi(20.0)).color(ACCENT));
                                });
                            });
                            let w = ui.available_width();
                            let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 6.0), egui::Sense::hover());
                            ui.painter().rect_filled(rect, 3.0, BORDER);
                            let mut fill = rect;
                            fill.set_width(rect.width() * (b.score / 100.0).clamp(0.0, 1.0) as f32);
                            ui.painter().rect_filled(fill, 3.0, ACCENT);
                            let mut facts = vec![b.reached.to_string()];
                            if let Some(f) = b.fps {
                                facts.push(format!("{f:.0} fps"));
                            }
                            if let Some(r) = b.render {
                                facts.push(format!("picture {:.0}%", r * 100.0));
                            }
                            if let Some(v) = b.vram_gb {
                                facts.push(format!("{v:.1} GB VRAM"));
                            }
                            facts.push(format!("{} testers", b.testers));
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(facts.join("  ·  ")).size(13.0).color(DIM));
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if let Some(repo) = &b.repo {
                                        if ui.link("GitHub").clicked() {
                                            c::open_url(&format!("https://github.com/{repo}"));
                                        }
                                    }
                                    if ui.link("Report").clicked() {
                                        c::open_url(&b.report_url());
                                    }
                                });
                            });
                        });
                        ui.add_space(8.0);
                    }
                    ui.label(
                        RichText::new("Ranked as on the site: builds that are being tested and have at least 10 reports with a screenshot or video.")
                            .size(13.0)
                            .color(DIM),
                    );
                }
            }
            ui.add_space(20.0);
        });
        if let Some(l) = pick {
            let root = self.settings.root_of(l);
            self.use_runner(&ctx, l, Some(root));
        }
        if let Some(b) = get_other {
            self.start_other_install(&ctx, b);
        }
        if let Some(k) = play_other {
            self.play_other(&ctx, &k);
        }
        if let Some(k) = use_other {
            self.use_other(&ctx, &k);
        }
    }
}

fn progress_line(ui: &mut egui::Ui, p: f32) {
    let w = ui.available_width().min(640.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 6.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, 3.0, BORDER);
    let mut fill = rect;
    fill.set_width(rect.width() * p.clamp(0.0, 1.0));
    ui.painter().rect_filled(fill, 3.0, ACCENT);
}

/// Release notes on Home, scrolling in the height there is.
fn notes_scroll(ui: &mut egui::Ui, lines: &[(String, bool)], height: f32) {
    egui::ScrollArea::vertical().id_salt("notes").max_height(height).auto_shrink([false, false]).show(ui, |ui| {
        ui.set_max_width(640.0);
        for (line, head) in lines {
            if line.is_empty() {
                ui.add_space(4.0);
            } else if *head {
                ui.add_space(4.0);
                ui.label(RichText::new(line).font(semi(15.0)).color(FG));
            } else {
                ui.label(RichText::new(line).size(13.5).color(DIM));
            }
        }
    });
}

/// Home's big button; true when it was clicked.
fn play_button(ui: &mut egui::Ui, label: &str, enabled: bool) -> bool {
    let b = egui::Button::new(RichText::new(label).font(semi(21.0)).color(Color32::from_rgb(20, 10, 16)))
        .fill(if enabled { ACCENT } else { Color32::from_rgb(90, 50, 70) })
        .stroke(Stroke::NONE)
        .corner_radius(12)
        .min_size(Vec2::new(200.0, 60.0));
    let r = ui.add_enabled(enabled, b);
    if r.hovered() && enabled {
        ui.painter().rect_stroke(r.rect, 12.0, Stroke::new(2.0, ACCENT_HOVER), egui::StrokeKind::Outside);
    }
    r.clicked()
}

/// One card per release on the Release notes page, the newest one open.
fn rel_cards(ui: &mut egui::Ui, rels: &[RelNote], installed: Option<&str>) {
    for (i, r) in rels.iter().enumerate() {
        let mut head = format!("{}   ·   {}", r.tag, r.date);
        if r.pre {
            head.push_str("   ·   test build");
        }
        if installed == Some(r.tag.as_str()) {
            head.push_str("   ·   installed");
        }
        card(ui, "", |ui| {
            egui::CollapsingHeader::new(RichText::new(head).font(semi(16.0)))
                .id_salt(("rel", &r.tag))
                .default_open(i == 0)
                .show(ui, |ui| notes_ui(ui, &r.lines));
        });
        ui.add_space(8.0);
    }
}

/// Graphics card makers as coloured chips: NVIDIA green, AMD red, Intel blue.
fn gpu_chips(ui: &mut egui::Ui, labels: &[&str]) {
    for t in labels {
        let col = if t.starts_with("NVIDIA") {
            Color32::from_rgb(118, 185, 0)
        } else if t.starts_with("AMD") {
            Color32::from_rgb(237, 56, 64)
        } else if t.starts_with("Intel") {
            Color32::from_rgb(56, 150, 235)
        } else {
            DIM
        };
        let galley = egui::WidgetText::from(RichText::new(*t).font(semi(12.5)).color(col)).into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Body);
        let size = Vec2::new(galley.size().x + 32.0, 26.0);
        let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        let p = ui.painter();
        p.rect(rect, 7.0, Color32::from_rgb(20, 22, 20), Stroke::new(1.0, col.gamma_multiply(0.45)), egui::StrokeKind::Inside);
        p.circle_filled(egui::pos2(rect.left() + 13.0, rect.center().y), 4.0, col);
        p.galley(egui::pos2(rect.left() + 23.0, rect.center().y - galley.size().y / 2.0), galley, col);
    }
}

/// The search box's text is in the runner's name or repository (case ignored); empty matches all.
/// Which Other runners a list shows.
#[derive(Clone, Copy, PartialEq)]
enum Which {
    /// Installed: with your runners.
    Mine,
    /// The Runners page's Not installed list, filtered by the search box.
    NotInstalled,
    /// Welcome page: the ones best for this graphics card.
    Best,
    /// Welcome page: all the others.
    More,
}

/// Counts the time an Other runner is open, on a worker thread.
fn started_other(sh: &SharedRef, ctx: &egui::Context, key: String, name: String, mut child: std::process::Child) {
    set_status(sh, ctx, format!("Started {name}."), Tone::Good);
    let (sh, ctx) = (sh.clone(), ctx.clone());
    thread::spawn(move || {
        played::watch(&key, &mut child);
        sh.lock().unwrap().game_ended = true;
        ctx.request_repaint();
    });
}

fn move_failed(e: &str) {
    dialog::message().set_title("Hotwire").set_level(rfd::MessageLevel::Warning).set_description(e).show();
}

/// Hover text on a greyed-out Install, for a runner whose GitHub page is gone.
fn cant_install(l: c::Layer) -> String {
    format!("Can't be installed: {} isn't on GitHub any more.", l.name())
}

fn matches_search(q: &str, name: &str, repo: &str) -> bool {
    let q = q.trim().to_lowercase();
    q.is_empty() || name.to_lowercase().contains(&q) || repo.to_lowercase().contains(&q)
}

fn card(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui)) {
    card_frame(ui, false, |ui| {
        if !title.is_empty() {
            ui.label(RichText::new(title).font(semi(16.0)));
            ui.add_space(6.0);
        }
        add(ui);
    });
}

/// A card; `on` draws it with a pink edge (the runner in use).
fn card_frame(ui: &mut egui::Ui, on: bool, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::NONE
        .fill(CARD)
        .stroke(Stroke::new(if on { 1.5 } else { 1.0 }, if on { ACCENT } else { BORDER }))
        .corner_radius(14)
        .inner_margin(Margin::same(18))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
}

/// A line with a folder in it, cut off with … (the whole line shows on hover) so a long folder
/// doesn't make its card wider than the others. `button`: leave room for a small one after it.
fn path_line(ui: &mut egui::Ui, text: String, color: Color32, button: bool) {
    let room = ui.available_width() - if button { 185.0 } else { 0.0 };
    ui.scope(|ui| {
        ui.set_max_width(room);
        ui.add(egui::Label::new(RichText::new(text).size(13.0).color(color)).truncate());
    });
}

fn page_title(ui: &mut egui::Ui, title: &str, sub: &str) {
    ui.add_space(4.0);
    ui.label(RichText::new(title).font(semi(26.0)));
    ui.label(RichText::new(sub).color(DIM));
    ui.add_space(12.0);
}

/// The runners that suit the graphics card best, best first (by Portwatch VI's scores),
/// leaving out any that GitHub no longer has.
fn suggested_for(amd_only: bool) -> Vec<c::Layer> {
    use c::Layer::*;
    let pref: &[c::Layer] = if amd_only { &[LarpAmd, Larp, Bogdy, ReVictory] } else { &[Vodka, Larp, LarpAmd, ReVictory] };
    pref.iter().copied().filter(|l| !c::is_gone(*l) && !catalog::retired(*l)).take(3).collect()
}

/// One sidebar entry; returns true when clicked.
fn nav_item(ui: &mut egui::Ui, icon: &str, label: &str, on: bool) -> bool {
    let w = ui.available_width();
    let (rect, r) = ui.allocate_exact_size(Vec2::new(w, 36.0), egui::Sense::click());
    let p = ui.painter();
    if on {
        p.rect_filled(rect, 8.0, Color32::from_rgb(44, 22, 34));
        p.rect_filled(egui::Rect::from_min_size(rect.min + Vec2::new(0.0, 8.0), Vec2::new(3.0, 20.0)), 2.0, ACCENT);
    } else if r.hovered() {
        p.rect_filled(rect, 8.0, Color32::from_white_alpha(8));
    }
    p.text(rect.left_center() + Vec2::new(14.0, 0.0), egui::Align2::LEFT_CENTER, icon, FontId::proportional(15.0), if on { ACCENT } else { DIM });
    p.text(rect.left_center() + Vec2::new(42.0, 0.0), egui::Align2::LEFT_CENTER, label, semi(14.5), if on { FG } else { Color32::from_rgb(200, 201, 208) });
    r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// Release notes as headings and lines.
fn notes_ui(ui: &mut egui::Ui, lines: &[(String, bool)]) {
    for (line, head) in lines {
        if line.is_empty() {
            ui.add_space(4.0);
        } else if *head {
            ui.add_space(4.0);
            ui.label(RichText::new(line).font(semi(15.0)).color(FG));
        } else {
            ui.label(RichText::new(line).size(13.5).color(DIM));
        }
    }
}

/// One row of the System card; returns the row's rectangle.
fn sys_row(ui: &mut egui::Ui, name: &str, value: &str, good: bool, line_after: bool) -> egui::Rect {
    let row = ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(Vec2::new(10.0, 20.0), egui::Sense::hover());
        ui.painter().circle_filled(r.center(), 3.5, if good { GOOD } else { WARN });
        ui.label(name);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(RichText::new(value).font(mono(12.5)).color(DIM));
        });
    });
    if line_after {
        ui.add_space(2.0);
        let w = ui.available_width();
        let (r, _) = ui.allocate_exact_size(Vec2::new(w, 1.0), egui::Sense::hover());
        ui.painter().rect_filled(r, 0.0, BORDER);
        ui.add_space(2.0);
    }
    row.response.rect
}

fn size_text(bytes: u64) -> String {
    let mb = bytes as f64 / 1048576.0;
    if mb >= 1024.0 {
        format!("{:.1} GB", mb / 1024.0)
    } else if mb >= 1.0 {
        format!("{mb:.0} MB")
    } else {
        format!("{} KB", bytes.div_ceil(1024))
    }
}

/// Minimizes Hotwire while the game runs, and brings it back with the exit code when it ends.
/// Blocks: runs on a worker thread.
fn watch_game(sh: &SharedRef, ctx: &egui::Context, mut child: std::process::Child, log: PathBuf) {
    let name = ln();
    sh.lock().unwrap().running = true;
    let text = if c::layer().hotwire_starts() { format!("{name} is running.  F10 settings · F9 overlay · Alt+Enter fullscreen") } else { format!("{name} is open. Hotwire waits until it closes.") };
    set_status(sh, ctx, text, Tone::Fg);
    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
    let code = played::watch(&played::own_key(c::layer()), &mut child).unwrap_or(-1);
    {
        let mut s = sh.lock().unwrap();
        s.running = false;
        s.refresh = true;
    }
    if code == 0 {
        set_status(sh, ctx, format!("{name} closed."), Tone::Dim);
    } else {
        set_status(sh, ctx, format!("{name} stopped with code {code}."), Tone::Bad);
    }
    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    if code != 0 {
        // Only once the window is back: Windows hides a dialog whose window is minimized, and
        // Hotwire would wait on a dialog nobody can see.
        thread::sleep(Duration::from_millis(800));
        sh.lock().unwrap().popup = Some((format!("{name} stopped with code {code}."), Some(log).filter(|l| l.is_file())));
        ctx.request_repaint();
    }
    sh.lock().unwrap().game_ended = true;
    ctx.request_repaint();
}

/// VODKA: downloads the runtime packages that aren't there yet (all of them on a new install).
/// Returns how many it installed. Runs on a worker thread.
fn install_missing_runtimes(sh: &SharedRef, ctx: &egui::Context, root: &std::path::Path) -> c::Res<usize> {
    install_runtimes(sh, ctx, root, &rt::missing(root))
}

fn install_runtimes(sh: &SharedRef, ctx: &egui::Context, root: &std::path::Path, list: &[&rt::Package]) -> c::Res<usize> {
    let n = list.len();
    for (i, p) in list.iter().enumerate() {
        let mut last = Instant::now() - Duration::from_secs(1);
        let mut progress = |what: &str, done: u64, total: u64| {
            if last.elapsed() < Duration::from_millis(100) && done < total {
                return;
            }
            last = Instant::now();
            let mut s = sh.lock().unwrap();
            s.progress = Some(if total > 0 { done as f32 / total as f32 } else { 0.0 });
            s.status = format!("VODKA runtimes {} of {n}: {what}  {:.1} MB", i + 1, done as f64 / 1048576.0);
            s.tone = Some(Tone::Fg);
            drop(s);
            ctx.request_repaint();
        };
        progress(p.title, 0, 0);
        rt::install(root, p, &mut progress)?;
    }
    sh.lock().unwrap().progress = None;
    Ok(n)
}

/// Downloads and swaps in a new Hotwire.exe. Runs on a worker thread.
fn install_self(sh: &SharedRef, ctx: &egui::Context, u: c::SelfUpdate) -> SelfState {
    let v = u.version.clone();
    let mut last = Instant::now() - Duration::from_secs(1);
    let r = c::install_self_update(&u, |done, total| {
        if last.elapsed() < Duration::from_millis(150) && done < total {
            return;
        }
        last = Instant::now();
        sh.lock().unwrap().me = SelfState::Downloading(v.clone(), if total > 0 { done as f32 / total as f32 } else { 0.0 });
        ctx.request_repaint();
    });
    match r {
        Ok(()) => SelfState::Installed(u.version),
        Err(e) => SelfState::Failed(e),
    }
}

/// Downloads and unpacks an Other runner. Runs on a worker thread.
/// Returns whether it installed.
/// `was`: the runner as it is installed now, which keeps its folder and what it follows.
fn install_other(sh: &SharedRef, ctx: &egui::Context, b: &pw::Listed, o: &ot::Offer, was: Option<&ot::Installed>) -> bool {
    let ot::Offer::Install { tag, asset, .. } = o else { return false };
    let dir = was.map(|i| i.dir.clone()).unwrap_or_else(|| ot::folder_for(&b.name));
    set_status(sh, ctx, format!("Downloading {} {tag}...", b.name), Tone::Fg);
    let mut last = Instant::now() - Duration::from_secs(1);
    let name = b.name.clone();
    let r = ot::install(o, &dir, |done, total| {
        if last.elapsed() < Duration::from_millis(150) && done < total {
            return;
        }
        last = Instant::now();
        let mut s = sh.lock().unwrap();
        s.progress = Some(if total > 0 { done as f32 / total as f32 } else { 0.0 });
        s.status = format!("Downloading {name} {tag}  {:.1} / {:.1} MB", done as f64 / 1048576.0, total.max(asset.size) as f64 / 1048576.0);
        s.tone = Some(Tone::Fg);
        drop(s);
        ctx.request_repaint();
    });
    sh.lock().unwrap().progress = None;
    match r {
        Ok(n) => {
            let exe = ot::guess_exe(&dir);
            let note = if exe.is_some() { "Press Play to start it." } else { "Choose which exe Play starts." };
            set_status(sh, ctx, format!("{} {tag} installed ({n} files). {note}", b.name), Tone::Good);
            sh.lock().unwrap().other_done.push((b.key.clone(), ot::Installed { name: b.name.clone(), repo: b.repo.clone(), tag: tag.clone(), dir, exe, want: was.map(|i| i.want.clone()).unwrap_or_default() }));
            ctx.request_repaint();
            true
        }
        Err(e) => {
            set_status(sh, ctx, format!("{}: {e}", b.name), Tone::Bad);
            ctx.request_repaint();
            false
        }
    }
}

/// Without GitHub: the notes Hotwire saved last time, else what the folder's BUILD.txt says.
fn offline_notes(sh: &SharedRef, root: &std::path::Path, ch: &c::Channel) {
    let installed = c::installed_tag(root);
    let mut s = sh.lock().unwrap();
    if let Some(rel) = c::cached_releases(ch.layer) {
        s.releases = rel_notes(&rel, ch);
        let r = installed.as_deref().and_then(|t| rel.iter().find(|r| r.tag_name == t)).or_else(|| c::find_latest(&rel, ch).and_then(|f| rel.iter().find(|r| r.tag_name == f.release.tag_name)));
        if let Some(r) = r {
            s.notes = Some(Notes { tag: r.tag_name.clone(), pre: r.is_test(), lines: c::notes_lines(r.body.as_deref().unwrap_or("")), about: false });
            return;
        }
    }
    let note = c::build_note(root);
    if !note.is_empty() {
        let tag = match installed {
            Some(t) => format!("{} {t}", ch.layer.name()),
            None => ch.layer.name().to_string(),
        };
        s.notes = Some(Notes { tag, pre: false, lines: note.into_iter().map(|l| (l, false)).collect(), about: true });
    }
}

/// The update check, download, hash check and install. Runs on a worker thread.
fn run_update(sh: &SharedRef, ctx: &egui::Context, root: &std::path::Path, ch: &c::Channel, force: bool) -> c::Res<()> {
    set_status(sh, ctx, "Checking for updates...", Tone::Dim);
    set_larp(sh, LarpState::Checking);
    let have = c::is_larp_folder(root);
    let releases = match c::fetch_releases() {
        Ok(r) => r,
        Err(e) => {
            let gone = c::is_gone(c::layer());
            let msg = match (gone, have) {
                (true, true) => format!("{e} You can still play the installed version, but it can't be updated."),
                (true, false) => format!("{e} Pick another runner on the Runners page."),
                (false, true) => "Couldn't reach GitHub. You can still play the installed version.".to_string(),
                (false, false) => format!("Couldn't reach GitHub: {e}"),
            };
            set_status(sh, ctx, msg, Tone::Warn);
            set_larp(sh, LarpState::Failed);
            offline_notes(sh, root, ch);
            ctx.request_repaint();
            return Ok(());
        }
    };
    let mut installed = c::installed_tag(root);
    if installed.is_none() && have {
        installed = c::identify_installed(root, &releases);
    }
    let Some(found) = c::find_latest(&releases, ch) else {
        set_status(sh, ctx, format!("No {} build on the releases page.", ch.label), Tone::Warn);
        set_larp(sh, LarpState::Failed);
        return Ok(());
    };
    {
        let mut s = sh.lock().unwrap();
        s.last_check = Some(Instant::now());
        s.releases = rel_notes(&releases, ch);
        s.notes = Some(Notes {
            tag: found.release.tag_name.clone(),
            pre: found.release.is_test(),
            lines: c::notes_lines(found.release.body.as_deref().unwrap_or("")),
            about: false,
        });
        s.refresh = true;
    }
    let tag = found.release.tag_name.clone();
    if !force && installed.as_deref() == Some(tag.as_str()) {
        if c::layer() == c::Layer::Vodka && !rt::missing(root).is_empty() {
            let n = install_missing_runtimes(sh, ctx, root)?;
            set_status(sh, ctx, format!("✓  Installed {n} VODKA runtime package{}", if n == 1 { "" } else { "s" }), Tone::Good);
            let mut s = sh.lock().unwrap();
            s.larp = LarpState::UpToDate;
            s.refresh = true;
            return Ok(());
        }
        // The badge says "Up to date"; the line under it says when it was checked.
        set_status(sh, ctx, "", Tone::Dim);
        let mut s = sh.lock().unwrap();
        s.checked = true;
        s.larp = LarpState::UpToDate;
        return Ok(());
    }
    // Back on a stable channel after a test build: keep the newer test build until stable catches up.
    if !force {
        if let Some(i) = installed.as_deref() {
            if let (Some(have_v), Some(new_v)) = (c::parse_version(i), c::parse_version(&tag)) {
                if have_v > new_v {
                    set_status(sh, ctx, format!("You have {i}, newer than {tag}"), Tone::Dim);
                    let mut s = sh.lock().unwrap();
                    s.checked = true;
                    s.larp = LarpState::UpToDate;
                    return Ok(());
                }
            }
        }
    }

    let what = match &installed {
        None if have => format!("Updating to {tag}"),
        None => format!("Installing {tag}"),
        Some(i) if *i == tag => format!("Reinstalling {tag}"),
        Some(i) => format!("Updating {i} → {tag}"),
    };
    let work = c::download_dir();
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let zip = work.join(&found.asset.name);
    set_larp(sh, LarpState::Updating);

    let mut last = Instant::now() - Duration::from_secs(1);
    c::download(&found.asset.browser_download_url, &zip, found.asset.size, |done, total| {
        if last.elapsed() < Duration::from_millis(100) && done < total {
            return;
        }
        last = Instant::now();
        let mut s = sh.lock().unwrap();
        s.progress = Some(if total > 0 { done as f32 / total as f32 } else { 0.0 });
        s.status = format!("{what}: {:.1} / {:.1} MB", done as f64 / 1048576.0, total as f64 / 1048576.0);
        s.tone = Some(Tone::Fg);
        drop(s);
        ctx.request_repaint();
    })?;

    set_status(sh, ctx, format!("{what}: checking the download..."), Tone::Fg);
    let actual = c::sha256_file(&zip)?;
    if let Some(expected) = c::expected_hash(&found) {
        if expected != actual {
            let _ = std::fs::remove_dir_all(&work);
            set_status(sh, ctx, "The download was damaged (SHA-256 mismatch). Nothing was changed. Try again.", Tone::Bad);
            set_larp(sh, LarpState::Failed);
            return Ok(());
        }
    }

    set_status(sh, ctx, format!("{what}: installing (your cache, saves and settings are kept)..."), Tone::Fg);
    if have && c::layer().hotwire_starts() && c::Settings::load_save_copies() {
        // Updates never touch the saves, but a new version of a runner can write them differently.
        let _ = c::copy_saves(c::layer(), root, &format!("before updating to {tag}"));
    }
    c::install_from_zip(&zip, root, &tag, &actual, installed.as_deref())?;
    let _ = std::fs::remove_dir_all(&work);
    if c::layer() == c::Layer::Vodka {
        sh.lock().unwrap().refresh = true;
        install_missing_runtimes(sh, ctx, root).map_err(|e| format!("VODKA {tag} is installed, but a runtime failed: {e}"))?;
    }
    let pre = if found.release.is_test() { " (test build)" } else { "" };
    set_status(sh, ctx, format!("✓  {} {tag} installed{pre}", ln()), Tone::Good);
    let mut s = sh.lock().unwrap();
    s.checked = true;
    s.larp = LarpState::UpToDate;
    if found.release.is_test() {
        s.popup = Some((format!("{tag} is a test build and may cause problems. If it does, use Settings → Restore previous version, or pick a stable build."), None));
    }
    Ok(())
}

/// Downloads the installed version again and puts back the files that are missing or differ.
/// Runs on a worker thread.
fn run_repair(sh: &SharedRef, ctx: &egui::Context, root: &std::path::Path, ch: &c::Channel, tag: &str) -> c::Res<()> {
    set_status(sh, ctx, format!("Repair: looking up {} {tag}...", ln()), Tone::Fg);
    let releases = c::fetch_releases().map_err(|e| format!("couldn't reach GitHub ({e})"))?;
    let found = c::find_tag(&releases, tag, ch).ok_or_else(|| format!("{tag} has no {} package on the releases page. Pick the build you have in Settings → Updates.", ch.label))?;
    let work = c::download_dir();
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let zip = work.join(&found.asset.name);

    let mut last = Instant::now() - Duration::from_secs(1);
    let progress = |s: &mut Shared, f: f32, text: String| {
        s.progress = Some(f);
        s.status = text;
        s.tone = Some(Tone::Fg);
    };
    c::download(&found.asset.browser_download_url, &zip, found.asset.size, |done, total| {
        if last.elapsed() < Duration::from_millis(100) && done < total {
            return;
        }
        last = Instant::now();
        let f = if total > 0 { done as f32 / total as f32 } else { 0.0 };
        progress(&mut sh.lock().unwrap(), f, format!("Repair: downloading {tag}  {:.1} / {:.1} MB", done as f64 / 1048576.0, total as f64 / 1048576.0));
        ctx.request_repaint();
    })?;

    set_status(sh, ctx, "Repair: checking the download...", Tone::Fg);
    if let Some(expected) = c::expected_hash(&found) {
        if c::sha256_file(&zip)? != expected {
            let _ = std::fs::remove_dir_all(&work);
            return Err("the download was damaged (SHA-256 mismatch). Nothing was changed. Try again.".into());
        }
    }

    let mut last = Instant::now() - Duration::from_secs(1);
    let r = c::repair_from_zip(&zip, root, |k, n| {
        if last.elapsed() < Duration::from_millis(100) && k < n {
            return;
        }
        last = Instant::now();
        progress(&mut sh.lock().unwrap(), k as f32 / n.max(1) as f32, format!("Repair: checking files  {k} of {n}"));
        ctx.request_repaint();
    });
    let _ = std::fs::remove_dir_all(&work);
    let (mut checked, mut fixed) = r?;
    if c::layer() == c::Layer::Vodka {
        // The runtimes: every file against its SHA-256, and the packages with a broken one again.
        let mut redo = Vec::new();
        for (k, p) in rt::PACKAGES.iter().enumerate() {
            progress(&mut sh.lock().unwrap(), k as f32 / rt::PACKAGES.len() as f32, format!("Repair: checking runtimes  {} of {}", k + 1, rt::PACKAGES.len()));
            ctx.request_repaint();
            checked += p.members.len();
            let bad = rt::broken(root, p);
            if !bad.is_empty() {
                fixed.extend(bad.iter().map(|b| if p.folder.is_empty() { b.to_string() } else { format!("{}\\{b}", p.folder) }));
                redo.push(p);
            }
        }
        install_runtimes(sh, ctx, root, &redo)?;
    }
    let msg = match fixed.len() {
        0 => format!("✓  All {checked} {} files are fine: nothing needed repairing.", ln()),
        1 => format!("✓  Repaired 1 file ({}). The other {} were fine.", fixed[0], checked - 1),
        n => format!("✓  Repaired {n} files. The other {} were fine.", checked - n),
    };
    set_status(sh, ctx, msg, Tone::Good);
    Ok(())
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if !self.started {
            self.started = true;
            if let Some(cli) = self.cli.take() {
                self.run_cli(&ctx, cli);
            } else if self.settings.first {
                // Nothing is downloaded until the player has picked a runner.
                self.page = Page::Welcome;
                self.check_self(&ctx, self.settings.auto_self);
                self.load_port(&ctx, false);
                let (sh, ctx2) = (self.shared.clone(), ctx.clone());
                thread::spawn(move || {
                    let found = c::find_runner_folders();
                    sh.lock().unwrap().found = Some(found);
                    ctx2.request_repaint();
                });
            } else if self.other().is_some() {
                // Hotwire's own runners rest: nothing of theirs is asked for, checked or downloaded.
                self.refresh_info();
                self.check_self(&ctx, self.settings.auto_self);
                if !self.settings.auto_update {
                    set_status(&self.shared, &ctx, "Automatic update check is off.", Tone::Dim);
                }
            } else {
                self.first_run();
                self.offer_saves(&ctx);
                self.check_self(&ctx, self.settings.auto_self);
                if self.settings.auto_update || !self.info.have {
                    self.start_update(&ctx, false);
                } else {
                    set_status(&self.shared, &ctx, "Automatic update check is off.", Tone::Dim);
                    self.load_notes(&ctx);
                }
            }
        }
        if self.exit_on_close && std::mem::take(&mut self.shared.lock().unwrap().game_ended) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }

        // Messages from worker threads. A dialog waits while the window is minimized: Windows
        // would hide it, and Hotwire would hang on it.
        let minimized = ctx.input(|i| i.viewport().minimized).unwrap_or(false);
        let (refresh, popup, off) = {
            let mut s = self.shared.lock().unwrap();
            let popup = if minimized || self.exit_on_close { None } else { s.popup.take() };
            (std::mem::take(&mut s.refresh), popup, std::mem::take(&mut s.turn_off_auto))
        };
        if off {
            self.settings.auto_update = false;
            self.settings.save();
        }
        if refresh || self.info_at.is_none_or(|t| t.elapsed() > Duration::from_secs(2)) {
            self.refresh_info();
        }
        if let Some((text, log)) = popup {
            let mut d = dialog::message().set_title("Hotwire").set_level(rfd::MessageLevel::Warning);
            if log.is_some() {
                d = d.set_description(format!("{text}\n\nOpen the log?")).set_buttons(rfd::MessageButtons::YesNo);
            } else {
                d = d.set_description(text).set_buttons(rfd::MessageButtons::Ok);
            }
            if d.show() == rfd::MessageDialogResult::Yes {
                if let Some(l) = log {
                    c::open_file(&l);
                }
            }
        }

        // Every 6 hours.
        if self.last_self.elapsed() > Duration::from_secs(6 * 3600) {
            self.check_self(&ctx, self.settings.auto_self);
        }
        if self.settings.auto_update && self.other().is_none() && self.page != Page::Welcome && self.last_auto.elapsed() > Duration::from_secs(6 * 3600) && !self.busy() {
            self.start_update(&ctx, false);
        }
        // Installed Other runners: after the runner in use, so the two never download at once.
        self.take_other_done();
        if self.others_at.elapsed() > Duration::from_secs(6 * 3600) {
            self.others_due = true;
        }
        if self.others_due && self.settings.auto_update && self.page != Page::Welcome && !self.busy() {
            self.others_due = false;
            self.others_at = Instant::now();
            self.update_others(&ctx, None);
        }
        ctx.request_repaint_after(Duration::from_secs(30));

        if self.page == Page::Welcome {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(BG).inner_margin(Margin { left: 40, right: 40, top: 28, bottom: 0 }))
                .show(ui, |ui| ui.push_id("welcome", |ui| self.welcome_page(ui)).inner);
            return;
        }
        egui::Panel::left("nav")
            .exact_size(212.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::NONE.fill(Color32::from_rgb(17, 18, 22)).inner_margin(Margin::symmetric(16, 0)).stroke(Stroke::new(1.0, BORDER)))
            .show(ui, |ui| self.sidebar(ui));

        if self.page != Page::Home {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(BG).inner_margin(Margin { left: 28, right: 24, top: 22, bottom: 0 }))
                .show(ui, |ui| {
                    // The status line, so what a page does shows there too.
                    // Each page keeps its own scroll position.
                    let page = self.page as u8;
                    ui.push_id(("page", page), |ui| match self.page {
                        Page::Runners => self.runners_page(ui),
                        Page::Notes => self.notes_page(ui),
                        Page::Status => self.status_page(ui),
                        Page::Saves => self.saves_page(ui),
                        Page::Mods => self.mods_page(ui),
                        _ => self.settings_page(ui),
                    });
                });
        } else {
            egui::Panel::right("side")
                .exact_size(372.0)
                .resizable(false)
                .show_separator_line(false)
                .frame(egui::Frame::NONE.fill(BG).inner_margin(Margin { left: 0, right: 24, top: 20, bottom: 16 }))
                .show(ui, |ui| self.main_right(ui));
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(BG).inner_margin(Margin { left: 24, right: 28, top: 20, bottom: 24 }))
                .show(ui, |ui| self.main_left(ui));
        }
        self.versions_window(&ctx);
        if self.show_dlls {
            if c::layer() == c::Layer::Vodka {
                self.runtimes_window(&ctx);
            } else {
                self.dll_window(&ctx);
            }
        }
    }
}

fn main() -> eframe::Result {
    // Remember where we were started from, and remove what a self-update left behind.
    c::cleanup_old_self();
    c::load_gone();
    catalog::load_cached();
    if std::env::args().any(|a| a == "--selftest") {
        selftest();
        return Ok(());
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Hotwire")
            .with_inner_size([1240.0, 800.0])
            .with_min_inner_size([1120.0, 760.0])
            .with_icon(app_icon()),
        ..Default::default()
    };
    eframe::run_native("Hotwire", options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}

/// `Hotwire.exe --selftest`: release lookup, GPU and existing Larp folders, written to selftest.txt.
fn selftest() {
    let mut out = String::new();
    // LARP's channels first. A runner GitHub can't give doesn't stop the rest of the test.
    let rel = match c::fetch_releases_for(c::Layer::Larp) {
        Ok(rel) => rel,
        Err(e) => {
            out.push_str(&format!("larp -> ERROR {e}\n"));
            Vec::new()
        }
    };
    {
        {
            for ch in c::CHANNELS.iter().filter(|_| !rel.is_empty()) {
                let line = match c::find_latest(&rel, ch) {
                    Some(f) => format!("{} -> {}  {}  {}", ch.key, f.release.tag_name, f.asset.name, c::expected_hash(&f).unwrap_or_default()),
                    None => format!("{} -> none", ch.key),
                };
                out.push_str(&line);
                out.push('\n');
            }
            for l in c::LAYERS.into_iter().filter(|l| *l != c::Layer::Larp) {
                let ch = c::channel_for(l, "");
                out.push_str(&match c::fetch_releases_for(l).map(|r| c::find_latest(&r, ch)) {
                    Ok(Some(f)) => format!("{} -> {}  {}  {}\n", l.key(), f.release.tag_name, f.asset.name, c::expected_hash(&f).unwrap_or_default()),
                    Ok(None) => format!("{} -> none\n", l.key()),
                    Err(e) => format!("{} -> ERROR {e}\n", l.key()),
                });
            }
            match pw::fetch() {
                Ok(r) => {
                    for (i, b) in r.ranked.iter().take(5).enumerate() {
                        out.push_str(&format!("portwatch #{} {} {:.1} {}\n", i + 1, b.key, b.score, b.reached));
                    }
                }
                Err(e) => out.push_str(&format!("portwatch ERROR {e}\n")),
            }
            let g = c::gpu();
            out.push_str(&format!("gpu: {} / {}\n", g.name, g.driver));
            out.push_str(&match c::check_self_update() {
                Ok(None) => format!("hotwire {}: up to date ({})\n", c::VERSION, c::SELF_REPO),
                Ok(Some(u)) => format!("hotwire {}: {} available, {} bytes, sha256 {}\n", c::VERSION, u.version, u.size, u.sha256.unwrap_or_default()),
                Err(e) => format!("hotwire {}: check failed: {e}\n", c::VERSION),
            });
            let cur = c::Settings::load().root();
            let s = c::saves_summary(&cur);
            out.push_str(&format!(
                "saves in {}: {} files, newest {}\n",
                cur.display(),
                s.files,
                s.newest.map(c::ago).unwrap_or("none".into())
            ));
            match c::newer_saves_elsewhere(&cur) {
                Some((d, t)) => out.push_str(&format!("newer save elsewhere: {} ({})\n", d.display(), c::ago(t))),
                None => out.push_str("newer save elsewhere: none\n"),
            }
            for d in c::find_existing_larp_folders() {
                let tag = c::installed_tag(&d).or_else(|| c::identify_installed(&d, &rel));
                out.push_str(&format!(
                    "larp folder: {}  version={}  game={}  dlss={}  fps={}\n",
                    d.display(),
                    tag.unwrap_or("?".into()),
                    c::game_dir(&d).map(|g| g.display().to_string()).unwrap_or("none".into()),
                    c::count_dlls(&d, "dlss"),
                    c::get_option(&d, "frame_rate").unwrap_or("?".into())
                ));
            }
        }
    }
    let _ = std::fs::write(c::exe_dir().join("selftest.txt"), out);
}
