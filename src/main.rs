#![windows_subsystem = "windows"]
//! Hotwire: an auto-updating launcher for LARP (https://github.com/larpcity/larp) and VODKA
//! (https://github.com/skuza-oss/vodka).

mod core;
mod icon;
mod runtimes;

use crate::core as c;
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
}

/// The chosen layer's name: "LARP" or "VODKA".
fn ln() -> &'static str {
    c::layer().name()
}

struct App {
    settings: c::Settings,
    shared: SharedRef,
    show_settings: bool,
    /// The DLL list window is open.
    show_dlls: bool,
    info: Info,
    info_at: Option<Instant>,
    started: bool,
    last_auto: Instant,
    last_self: Instant,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        setup_style(&cc.egui_ctx);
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
        App {
            settings: c::Settings::load(),
            shared,
            show_settings: std::env::args().any(|a| a == "--settings"),
            show_dlls: std::env::args().any(|a| a == "--dlls"),
            info: Info::default(),
            info_at: None,
            started: false,
            last_auto: Instant::now(),
            last_self: Instant::now(),
        }
    }

    fn root(&self) -> PathBuf {
        self.settings.root()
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
                let r = rfd::MessageDialog::new()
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
        if self.busy() || to == self.settings.layer() {
            return;
        }
        let amd_only = self.shared.lock().unwrap().gpu.as_ref().is_some_and(|g| g.amd && !g.nvidia);
        if to == c::Layer::Vodka && amd_only {
            let r = rfd::MessageDialog::new()
                .set_title("Hotwire")
                .set_level(rfd::MessageLevel::Warning)
                .set_description("VODKA supports NVIDIA RTX cards only, and this PC has an AMD card: VODKA says AMD cards often crash.\n\nSwitch to VODKA anyway?")
                .set_buttons(rfd::MessageButtons::YesNo)
                .show();
            if r != rfd::MessageDialogResult::Yes {
                return;
            }
        }
        let before = self.settings.layer.clone();
        self.settings.layer = to.key().into();
        c::set_layer(to);
        if self.settings.dir().is_none() {
            let found = c::find_existing_larp_folders();
            let mut chosen = None;
            for d in found {
                let r = rfd::MessageDialog::new()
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
                chosen = rfd::FileDialog::new()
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
        self.settings.save();
        {
            let mut s = self.shared.lock().unwrap();
            s.notes = None;
            s.larp = LarpState::Unknown;
            s.checked = false;
        }
        self.refresh_info();
        set_status(&self.shared, ctx, format!("Switched to {}.", to.name()), Tone::Dim);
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
            let Ok(rel) = c::fetch_releases() else { return };
            if c::installed_tag(&root).is_none() && c::is_larp_folder(&root) {
                c::identify_installed(&root, &rel);
            }
            if let Some(f) = c::find_latest(&rel, c::channel(&ch)) {
                let installed = c::installed_tag(&root);
                let tag = f.release.tag_name.clone();
                let mut s = sh.lock().unwrap();
                s.larp = if is_newer_build(installed.as_deref(), &tag) { LarpState::Available(tag) } else { LarpState::UpToDate };
                s.notes = Some(Notes {
                    tag: f.release.tag_name.clone(),
                    pre: f.release.is_test(),
                    lines: c::notes_lines(f.release.body.as_deref().unwrap_or("")),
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
        let root = self.root();
        if !c::is_larp_folder(&root) {
            self.start_update(ctx, false);
            return;
        }
        let game = match c::game_dir(&root) {
            Some(g) => g,
            None => match self.pick_game_dir() {
                Some(g) => g,
                None => return,
            },
        };
        if c::layer() == c::Layer::Vodka {
            self.play_vodka(ctx, root, game);
            return;
        }
        match c::start_game(&root, &game, self.settings.console == "series-s", self.settings.intro) {
            Err(e) => set_status(&self.shared, ctx, format!("Couldn't start LARP: {e}"), Tone::Bad),
            Ok((child, log)) => {
                let (sh, ctx) = (self.shared.clone(), ctx.clone());
                thread::spawn(move || watch_game(&sh, &ctx, child, log));
            }
        }
    }

    /// VODKA: puts in missing runtimes, registers VODKA's NVIDIA driver profile (Windows asks for
    /// administrator permission once if it needs it), then starts the game. On a worker thread.
    fn play_vodka(&mut self, ctx: &egui::Context, root: PathBuf, game: PathBuf) {
        self.shared.lock().unwrap().busy = true;
        let sh = self.shared.clone();
        let ctx = ctx.clone();
        let (series_s, intro) = (self.settings.console == "series-s", self.settings.intro);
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

    fn pick_game_dir(&mut self) -> Option<PathBuf> {
        let root = self.root();
        if !c::is_larp_folder(&root) {
            set_status(&self.shared, &egui::Context::default(), format!("Install {0} or choose the {0} folder first.", ln()), Tone::Warn);
            return None;
        }
        loop {
            let mut dlg = rfd::FileDialog::new().set_title(format!("Select the game folder (with {})", c::GAME_EXE));
            if let Some(g) = c::game_dir(&root) {
                dlg = dlg.set_directory(g);
            }
            let sel = dlg.pick_folder()?;
            if sel.join(c::GAME_EXE).is_file() {
                let _ = c::save_game_dir(&root, &sel);
                self.refresh_info();
                return Some(sel);
            }
            rfd::MessageDialog::new()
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
        let mut dlg = rfd::FileDialog::new().set_title(format!("Choose your {} folder (with {}), or an empty folder to install into", ln(), c::layer().exe_rel()));
        let cur = self.root();
        if cur.is_dir() {
            dlg = dlg.set_directory(&cur);
        }
        let Some(mut d) = dlg.pick_folder() else { return };
        if !c::is_larp_folder(&d) && c::is_larp_folder(&d.join(c::layer().folder())) {
            d = d.join(c::layer().folder());
        }
        if !c::is_larp_folder(&d) {
            let r = rfd::MessageDialog::new()
                .set_title("Hotwire")
                .set_description(format!("There is no {0} in:\n{1}\n\nInstall {0} into this folder?", ln(), d.display()))
                .set_buttons(rfd::MessageButtons::YesNo)
                .show();
            if r != rfd::MessageDialogResult::Yes {
                return;
            }
        }
        self.settings.larp_dir = Some(d);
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
        let r = rfd::MessageDialog::new()
            .set_title("Hotwire: your saves")
            .set_level(rfd::MessageLevel::Info)
            .set_description(format!(
                "Found a newer save in another LARP or VODKA folder:\n\n{}\nLast saved {}.\n\n{mine}\n\nCopy that save into the folder Hotwire uses?\nSave files it replaces are backed up first, and your F10 settings are kept.",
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

    fn import_saves_from(&mut self, ctx: &egui::Context, from: &std::path::Path) {
        if self.shared.lock().unwrap().running {
            set_status(&self.shared, ctx, format!("Close {} before copying saves.", ln()), Tone::Warn);
            return;
        }
        match c::import_saves(from, &self.root()) {
            Ok(n) => set_status(&self.shared, ctx, format!("✓  Copied your saves ({n} files) from {}", from.display()), Tone::Good),
            Err(e) => set_status(&self.shared, ctx, format!("Couldn't copy the saves: {e}"), Tone::Bad),
        }
        self.refresh_info();
    }

    fn import_saves_pick(&mut self, ctx: &egui::Context) {
        if self.busy() {
            return;
        }
        let Some(mut d) = rfd::FileDialog::new().set_title("Choose the old LARP or VODKA folder that has your saves").pick_folder() else { return };
        if !c::has_saves(&d) && c::has_saves(&d.join("Larp")) {
            d = d.join("Larp");
        }
        if !c::has_saves(&d) {
            rfd::MessageDialog::new()
                .set_title("Hotwire")
                .set_level(rfd::MessageLevel::Warning)
                .set_description(format!("There are no saves in:\n{}\n\nPick a LARP or VODKA folder (the one with data in it).", d.display()))
                .set_buttons(rfd::MessageButtons::Ok)
                .show();
            return;
        }
        let s = c::saves_summary(&d);
        let when = s.newest.map(c::ago).unwrap_or_else(|| "unknown".into());
        let r = rfd::MessageDialog::new()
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
        let r = rfd::MessageDialog::new()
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
            let r = rfd::MessageDialog::new()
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
        let r = rfd::MessageDialog::new()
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
        self.show_settings = false;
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
        let r = rfd::MessageDialog::new()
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
        self.show_settings = false;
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
        let r = rfd::MessageDialog::new()
            .set_title(format!("Repair {} files", ln()))
            .set_description(format!(
                "Download {name} {tag} again and put back every file that is missing or damaged?\n\nThe rest stays as it is. Your shader cache, saves and settings aren't touched."
            ))
            .set_buttons(rfd::MessageButtons::OkCancel)
            .show();
        if r != rfd::MessageDialogResult::Ok {
            return;
        }
        self.show_settings = false;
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
        if c::layer() == c::Layer::Vodka {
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
        self.show_settings = false;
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
            let Some(from) = rfd::FileDialog::new().set_title(format!("Pick {n}")).add_filter("DLL", &["dll"]).set_file_name(&n).pick_file() else { return };
            match c::add_dll(&self.root(), kind, &n, &from) {
                Ok(()) => set_status(&self.shared, ctx, format!("✓  Added {n}"), Tone::Good),
                Err(e) => {
                    rfd::MessageDialog::new().set_title("Hotwire").set_level(rfd::MessageLevel::Warning).set_description(&e).set_buttons(rfd::MessageButtons::Ok).show();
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
    fn header(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_centered(|ui| {
            ui.label(RichText::new("Hotwire").font(black(26.0)).color(ACCENT));
            ui.add_space(2.0);
            ui.label(RichText::new(format!("for {}", ln())).font(FontId::proportional(14.0)).color(DIM));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let gear = if self.show_settings { "✕" } else { "⚙" };
                let b = egui::Button::new(RichText::new(gear).size(19.0)).min_size(Vec2::splat(44.0)).corner_radius(10);
                if ui.add(b).on_hover_text(if self.show_settings { "Back" } else { "Settings" }).clicked() {
                    self.show_settings = !self.show_settings;
                    self.refresh_info();
                }
                ui.add_space(8.0);
                // Hotwire's own version and whether a newer one is out (laid out right to left).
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
                        let r = badge(ui, &format!("New version {}  ·  Update", u.version), Badge::New).on_hover_text(format!("Hotwire {} is out: click to download it", u.version));
                        if r.clicked() {
                            self.update_self_now(&ctx, u.clone());
                        }
                    }
                    SelfState::Downloading(v, p) => {
                        badge(ui, &format!("Downloading {v}… {:.0}%", p * 100.0), Badge::Wait);
                    }
                    SelfState::Installed(v) => {
                        let tip = if running { format!("Close {} first, then click to restart Hotwire", ln()) } else { "The new version is installed: click to restart Hotwire".to_string() };
                        let r = badge(ui, &format!("Restart to use {v}"), Badge::New).on_hover_text(tip);
                        if r.clicked() && !running {
                            c::restart_self();
                        }
                    }
                    SelfState::Failed(e) => {
                        badge(ui, "Couldn't check", Badge::Warn).on_hover_text(format!("Couldn't check for a new Hotwire: {e}"));
                    }
                }
                ui.add_space(2.0);
                ui.label(RichText::new(format!("Hotwire {}", c::VERSION)).font(mono(14.0)));
            });
        });
    }

    fn main_left(&mut self, ui: &mut egui::Ui) {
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
                    badge(ui, "Couldn't check", Badge::Warn).on_hover_text("The last update check didn't finish: see the line below");
                }
                _ => {}
            }
        });
        if install_now {
            self.start_update(ui.ctx(), false);
        }
        if !busy {
            let warn = if !self.info.have {
                format!("No {0} yet. Press Install, or choose your existing {0} folder in Settings (⚙).", ln())
            } else if self.info.game.is_none() {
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
            let w = ui.available_width().min(640.0);
            let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 6.0), egui::Sense::hover());
            ui.painter().rect_filled(rect, 3.0, BORDER);
            let mut fill = rect;
            fill.set_width(rect.width() * p.clamp(0.0, 1.0));
            ui.painter().rect_filled(fill, 3.0, ACCENT);
        }
        ui.add_space(14.0);

        let notes_h = (ui.available_height() - 96.0).max(80.0);
        {
            let s = self.shared.lock().unwrap();
            if let Some(n) = &s.notes {
                let title = format!("What's new in {}{}", n.tag, if n.pre { "  (test build)" } else { "" });
                ui.label(RichText::new(title).font(semi(16.0)));
                ui.add_space(4.0);
                egui::ScrollArea::vertical().id_salt("notes").max_height(notes_h - 30.0).auto_shrink([false, false]).show(ui, |ui| {
                    ui.set_max_width(640.0);
                    for (line, head) in &n.lines {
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
            } else {
                ui.allocate_space(Vec2::new(10.0, notes_h));
            }
        }

        ui.add_space(16.0);
        ui.horizontal(|ui| {
            let label = if running { "Running..." } else if self.info.have { "▶   Play" } else { "Install" };
            let b = egui::Button::new(RichText::new(label).font(semi(21.0)).color(Color32::from_rgb(20, 10, 16)))
                .fill(if busy || running { Color32::from_rgb(90, 50, 70) } else { ACCENT })
                .stroke(Stroke::NONE)
                .corner_radius(12)
                .min_size(Vec2::new(200.0, 60.0));
            let r = ui.add_enabled(!busy && !running, b);
            if r.hovered() && !busy && !running {
                ui.painter().rect_stroke(r.rect, 12.0, Stroke::new(2.0, ACCENT_HOVER), egui::StrokeKind::Outside);
            }
            if r.clicked() {
                self.play(ui.ctx());
            }
            ui.add_space(10.0);
            ui.vertical(|ui| {
                ui.add_space(10.0);
                let console = if self.settings.console == "series-s" { "Xbox Series S" } else { "Xbox Series X" };
                let intro = if self.settings.intro { "with intro" } else { "skips intro" };
                ui.label(RichText::new(format!("{console}  ·  {} fps  ·  {intro}", self.info.fps)).color(DIM));
                ui.label(RichText::new("Xbox and PlayStation controllers are detected automatically.").size(13.0).color(DIM));
            });
        });
    }

    fn main_right(&mut self, ui: &mut egui::Ui) {
        let busy = self.busy();
        let gpu = self.shared.lock().unwrap().gpu.clone();

        card(ui, "System", |ui| {
            let amd_only = gpu.as_ref().is_some_and(|g| g.amd && !g.nvidia);
            sys_row(ui, "Game folder", if self.info.game.is_some() { "found" } else { "not set" }, self.info.game.is_some(), true);
            let tag = self.info.tag.clone().unwrap_or_else(|| if self.info.have { "unknown".into() } else { "not installed".into() });
            sys_row(ui, ln(), &tag, self.info.tag.is_some(), true);
            let (name, text, ok, tip) = if c::layer() == c::Layer::Vodka {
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
            let row = sys_row(ui, name, &text, ok, true);
            let r = ui.interact(row, ui.scope_id().with("dllrow"), egui::Sense::click());
            if r.hovered() {
                ui.painter().rect_filled(row.expand(2.0), 6.0, Color32::from_white_alpha(8));
            }
            if r.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip).clicked() {
                self.show_dlls = true;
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
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.set_max_width(780.0);
            ui.add_space(6.0);
            ui.label(RichText::new("Settings").font(semi(26.0)));
            ui.add_space(10.0);

            card(ui, "Layer", |ui| {
                let cur = self.settings.layer();
                let mut pick = cur;
                ui.add_enabled_ui(!busy, |ui| {
                    ui.radio_value(&mut pick, c::Layer::Larp, "LARP  (LarpCity: NVIDIA, AMD and test builds)");
                    ui.radio_value(&mut pick, c::Layer::Vodka, "VODKA  (skuza's fork of LARP: NVIDIA RTX only)");
                });
                ui.label(
                    RichText::new("Each keeps its own folder, saves and settings. Hotwire installs, updates and starts the one you pick.")
                        .size(13.0)
                        .color(DIM),
                );
                if pick != cur {
                    self.switch_layer(&ctx, pick);
                }
            });
            ui.add_space(12.0);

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
                });
            });
            ui.add_space(12.0);

            card(ui, "Game", |ui| {
                let g = self.info.game.as_ref().map(|g| g.join(c::GAME_EXE).display().to_string()).unwrap_or_else(|| "not set".into());
                ui.label(RichText::new(g).font(mono(13.0)));
                ui.label(RichText::new(format!("Saved as the game's folder in game-dir.txt, in the {} folder. Use the folder of the Xbox Series game.", ln())).size(13.0).color(DIM));
                if ui.add_enabled(!busy, egui::Button::new("Change...")).clicked() {
                    self.pick_game_dir();
                }
            });
            ui.add_space(12.0);

            card(ui, "Saves", |ui| {
                let s = self.info.saves.clone();
                let text = match s.newest {
                    Some(t) => format!("Last saved {}  ·  {} files", c::ago(t), s.files),
                    None => "No saves in this folder yet.".into(),
                };
                ui.label(RichText::new(text).color(if s.newest.is_some() { FG } else { WARN }));
                ui.label(
                    RichText::new("Kept in data\\ in this folder: updates never touch them. Saves of another LARP or VODKA folder can be copied in here; save files that get replaced are backed up first.")
                        .size(13.0)
                        .color(DIM),
                );
                ui.horizontal(|ui| {
                    if ui.add_enabled(!busy && self.info.have, egui::Button::new("Import saves from another folder...")).clicked() {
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
            ui.add_space(12.0);

            card(ui, "Updates", |ui| {
                if ui.checkbox(&mut self.settings.auto_update, "Check for updates on startup and every 6 hours").changed() {
                    self.settings.save();
                }
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Build").color(DIM));
                    if c::layer() == c::Layer::Vodka {
                        ui.label(c::VODKA_CHANNEL.label);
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
                    let repo = c::layer().repo();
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
            ui.add_space(12.0);

            card(ui, "Tools", |ui| {
                ui.horizontal(|ui| {
                    if ui.add_enabled(!busy && self.info.have, egui::Button::new("NVIDIA shader heap fix")).clicked() {
                        self.nvidia_fix(&ctx);
                    }
                    ui.label(RichText::new("NVIDIA only: run once, and again after a driver update. Windows asks for admin permission.").size(13.0).color(DIM));
                });
                let have = self.info.have;
                let why = if self.shared.lock().unwrap().running { format!("Close {} first", ln()) } else { String::new() };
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
                if tool(ui, "Clear shader cache", !busy && have, &format!("Fixes broken graphics or crashes after a driver or {} update. The next start builds the cache again.", ln())) {
                    self.clear_cache(&ctx);
                }
                if tool(ui, &format!("Repair {} files", ln()), !busy && self.info.tag.is_some(), "Downloads the release again and puts back only the files that are broken or missing.") {
                    self.repair(&ctx);
                }
                if tool(ui, &format!("Reset {} settings", ln()), !busy && have, "Puts the F10 settings back to default. Your current settings are backed up first.") {
                    self.reset_settings(&ctx);
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("Copy bug report").clicked() {
                        self.copy_report(&ctx);
                    }
                    if ui.button("Open logs").clicked() {
                        c::open_path(&self.root().join("logs"));
                    }
                    ui.label(RichText::new("Versions, GPU, DLLs and the end of play.log, ready to paste into a GitHub issue.").size(13.0).color(DIM));
                });
            });
            ui.add_space(20.0);
        });
    }
}

fn card(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::NONE
        .fill(CARD)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(14)
        .inner_margin(Margin::same(18))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(title).font(semi(16.0)));
            ui.add_space(6.0);
            add(ui);
        });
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
    set_status(sh, ctx, format!("{name} is running.  F10 settings · F9 overlay · Alt+Enter fullscreen"), Tone::Fg);
    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
    let code = child.wait().ok().and_then(|s| s.code()).unwrap_or(-1);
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

/// The update check, download, hash check and install. Runs on a worker thread.
fn run_update(sh: &SharedRef, ctx: &egui::Context, root: &std::path::Path, ch: &c::Channel, force: bool) -> c::Res<()> {
    set_status(sh, ctx, "Checking for updates...", Tone::Dim);
    set_larp(sh, LarpState::Checking);
    let have = c::is_larp_folder(root);
    let releases = match c::fetch_releases() {
        Ok(r) => r,
        Err(e) => {
            let msg = if have { "Couldn't reach GitHub. You can still play the installed version.".to_string() } else { format!("Couldn't reach GitHub: {e}") };
            set_status(sh, ctx, msg, Tone::Warn);
            set_larp(sh, LarpState::Failed);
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
        s.notes = Some(Notes {
            tag: found.release.tag_name.clone(),
            pre: found.release.is_test(),
            lines: c::notes_lines(found.release.body.as_deref().unwrap_or("")),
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

        // Messages from worker threads. A dialog waits while the window is minimized: Windows
        // would hide it, and Hotwire would hang on it.
        let minimized = ctx.input(|i| i.viewport().minimized).unwrap_or(false);
        let (refresh, popup, off) = {
            let mut s = self.shared.lock().unwrap();
            let popup = if minimized { None } else { s.popup.take() };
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
            let mut d = rfd::MessageDialog::new().set_title("Hotwire").set_level(rfd::MessageLevel::Warning);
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
        if self.settings.auto_update && self.last_auto.elapsed() > Duration::from_secs(6 * 3600) && !self.busy() {
            self.start_update(&ctx, false);
        }
        ctx.request_repaint_after(Duration::from_secs(30));

        egui::Panel::top("header")
            .exact_size(72.0)
            .frame(egui::Frame::NONE.fill(BG).inner_margin(Margin::symmetric(24, 0)).stroke(Stroke::new(1.0, BORDER)))
            .show(ui, |ui| self.header(ui));

        if self.show_settings {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(BG).inner_margin(Margin { left: 24, right: 24, top: 20, bottom: 0 }))
                .show(ui, |ui| self.settings_page(ui));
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
    if std::env::args().any(|a| a == "--selftest") {
        selftest();
        return Ok(());
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Hotwire")
            .with_inner_size([1080.0, 780.0])
            .with_min_inner_size([960.0, 760.0])
            .with_icon(app_icon()),
        ..Default::default()
    };
    eframe::run_native("Hotwire", options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}

/// `Hotwire.exe --selftest`: release lookup, GPU and existing Larp folders, written to selftest.txt.
fn selftest() {
    let mut out = String::new();
    match c::fetch_releases() {
        Ok(rel) => {
            for ch in &c::CHANNELS {
                let line = match c::find_latest(&rel, ch) {
                    Some(f) => format!("{} -> {}  {}  {}", ch.key, f.release.tag_name, f.asset.name, c::expected_hash(&f).unwrap_or_default()),
                    None => format!("{} -> none", ch.key),
                };
                out.push_str(&line);
                out.push('\n');
            }
            c::set_layer(c::Layer::Vodka);
            out.push_str(&match c::fetch_releases().map(|r| c::find_latest(&r, &c::VODKA_CHANNEL)) {
                Ok(Some(f)) => format!("vodka -> {}  {}  {}\n", f.release.tag_name, f.asset.name, c::expected_hash(&f).unwrap_or_default()),
                Ok(None) => "vodka -> none\n".into(),
                Err(e) => format!("vodka -> ERROR {e}\n"),
            });
            c::set_layer(c::Layer::Larp);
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
        Err(e) => out.push_str(&format!("ERROR: {e}\n")),
    }
    let _ = std::fs::write(c::exe_dir().join("selftest.txt"), out);
}
