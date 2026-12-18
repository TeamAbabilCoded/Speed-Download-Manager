// Speed Download Manager - main window
// Dikembangkan oleh Muhammad Khairil (@karfeedd)

use crate::engine::{self, Engine, Job, ReqHeaders, Status};
use crate::icons::{self, Icon};
use crate::platform;
use crate::server::{self, UiEvent};
use crate::settings::{Category, Lang, Settings, Theme, CATEGORIES};
use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, FontId, Key, Layout, RichText, Rect, Sense, Stroke, TextureHandle,
};
use egui_extras::{Column, TableBuilder};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::SeqCst;
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const ACCENT: Color32 = Color32::from_rgb(14, 140, 220);
const ORANGE: Color32 = Color32::from_rgb(255, 152, 0);
pub const INSTAGRAM: &str = "https://instagram.com/karfeedd";
pub const SAWERIA: &str = "https://saweria.co/kardebleach";

fn tr(lang: Lang, id: &'static str, en: &'static str) -> &'static str {
    match lang {
        Lang::Id => id,
        Lang::En => en,
    }
}

pub fn fmt_size(b: u64) -> String {
    let f = b as f64;
    if f >= 1024.0 * 1024.0 * 1024.0 {
        format!("{:.2} GB", f / 1024.0 / 1024.0 / 1024.0)
    } else if f >= 1024.0 * 1024.0 {
        format!("{:.2} MB", f / 1024.0 / 1024.0)
    } else if f >= 1024.0 {
        format!("{:.1} KB", f / 1024.0)
    } else {
        format!("{} B", b)
    }
}

fn fmt_speed(bps: f64) -> String {
    if bps <= 0.0 {
        String::new()
    } else {
        format!("{}/s", fmt_size(bps as u64))
    }
}

fn fmt_eta(secs: f64) -> String {
    if !secs.is_finite() || secs <= 0.0 {
        return String::new();
    }
    let s = secs as u64;
    if s >= 86400 {
        format!("{}d {}h", s / 86400, (s % 86400) / 3600)
    } else if s >= 3600 {
        format!("{}h {}m", s / 3600, (s % 3600) / 60)
    } else if s >= 60 {
        format!("{}m {}s", s / 60, s % 60)
    } else {
        format!("{}s", s)
    }
}

fn fmt_date(ts: i64) -> String {
    chrono::DateTime::from_timestamp(ts, 0)
        .map(|d| d.with_timezone(&chrono::Local).format("%d/%m/%Y %H:%M").to_string())
        .unwrap_or_default()
}

fn short(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let head: String = s.chars().take(n.saturating_sub(1)).collect();
        format!("{}…", head)
    }
}


fn dir_for(s: &Settings, c: Category) -> String {
    if s.per_category_folder {
        Path::new(&s.download_dir).join(c.folder()).to_string_lossy().to_string()
    } else {
        s.download_dir.clone()
    }
}

pub fn icon_data() -> Arc<egui::IconData> {
    static ICON: std::sync::OnceLock<Arc<egui::IconData>> = std::sync::OnceLock::new();
    ICON.get_or_init(|| {
        Arc::new(egui::IconData { rgba: include_bytes!("../assets/icon64.rgba").to_vec(), width: 64, height: 64 })
    })
    .clone()
}

fn popup_builder(title: String, size: [f32; 2], pos: egui::Pos2, on_top: bool) -> egui::ViewportBuilder {
    let b = egui::ViewportBuilder::default()
        .with_title(title)
        .with_inner_size(size)
        .with_position(pos)
        .with_resizable(false)
        .with_maximize_button(false)
        .with_icon(icon_data());
    if on_top {
        b.with_always_on_top()
    } else {
        b
    }
}

/// Shows a separate OS window (like IDM's pop-ups). Returns true when the user closed it.
fn popup(ctx: &egui::Context, vid: egui::ViewportId, builder: egui::ViewportBuilder, mut body: impl FnMut(&mut egui::Ui)) -> bool {
    let title = builder.title.clone().unwrap_or_default();
    let mut closed = false;
    ctx.show_viewport_immediate(vid, builder, |ctx, class| {
        if class == egui::ViewportClass::Embedded {
            let mut open = true;
            egui::Window::new(title.clone())
                .id(egui::Id::new(vid))
                .collapsible(false)
                .resizable(false)
                .open(&mut open)
                .show(ctx, |ui| body(ui));
            if !open {
                closed = true;
            }
        } else {
            egui::CentralPanel::default().show(ctx, |ui| body(ui));
            if ctx.input(|i| i.viewport().close_requested()) {
                closed = true;
            }
        }
    });
    closed
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Filter {
    All,
    Cat(Category),
    Unfinished,
    Finished,
    Queue,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SortCol {
    Name,
    Size,
    Status,
    Date,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OptTab {
    General,
    Downloads,
    Browser,
}

struct ProbeInfo {
    name: Option<String>,
    size: Option<u64>,
    resumable: bool,
}

struct FileInfoDlg {
    key: u64,
    url: String,
    headers: ReqHeaders,
    file_name: String,
    name_edited: bool,
    dir: String,
    dir_edited: bool,
    category: Category,
    size: Option<u64>,
    probe: Arc<Mutex<Option<Result<ProbeInfo, String>>>>,
    probe_done: bool,
    resumable: Option<bool>,
    error: Option<String>,
    auto_start: bool,
}

enum Act {
    Click(u64, bool, bool),
    Ctx(u64),
    Open(u64),
    Progress(u64),
    Resume,
    Stop,
    Delete,
    Folder(u64),
    CopyUrl(u64),
    Redownload(u64),
    Sort(SortCol),
}

pub struct App {
    eng: Arc<Engine>,
    rx: Receiver<UiEvent>,
    server_ok: bool,
    lang: Lang,
    applied_theme: Option<Theme>,
    filter: Filter,
    search: String,
    selected: BTreeSet<u64>,
    last_clicked: Option<u64>,
    sort: (SortCol, bool),
    add_url: Option<String>,
    file_dlgs: Vec<FileInfoDlg>,
    dlg_key: u64,
    progress: BTreeSet<u64>,
    progress_details: BTreeSet<u64>,
    progress_tab: std::collections::HashMap<u64, u8>,
    open_when_done: BTreeSet<u64>,
    in_tray: bool,
    hwnd: isize,
    #[cfg(windows)]
    tray: Option<crate::tray::Tray>,
    tray_rx: Receiver<crate::tray::TrayCmd>,
    tray_tx: std::sync::mpsc::Sender<crate::tray::TrayCmd>,
    last_tooltip: std::time::Instant,
    opts: Option<(Settings, OptTab)>,
    sched: Option<crate::settings::Schedule>,
    about: bool,
    ext_help: bool,
    confirm_delete: Option<(Vec<u64>, bool)>,
    complete: Vec<u64>,
    quitting: bool,
    start_minimized: bool,
    first_frame: bool,
    logo: Option<TextureHandle>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, eng: Arc<Engine>, start_minimized: bool) -> Self {
        let (tx, rx) = channel();
        let (tray_tx, tray_rx) = channel();
        let e2 = eng.clone();
        let exts = Arc::new(move || e2.settings.lock().unwrap().ext_list());
        let server_ok = server::start(tx, cc.egui_ctx.clone(), exts);
        let mut style = (*cc.egui_ctx.style()).clone();
        style.spacing.item_spacing = vec2(8.0, 6.0);
        style.spacing.button_padding = vec2(10.0, 4.0);
        cc.egui_ctx.set_style(style);
        let lang = eng.settings.lock().unwrap().lang;
        let logo_img = egui::ColorImage::from_rgba_unmultiplied([128, 128], include_bytes!("../assets/logo128.rgba"));
        let logo = Some(cc.egui_ctx.load_texture("sdm-logo", logo_img, egui::TextureOptions::LINEAR));
        Self {
            eng,
            rx,
            server_ok,
            lang,
            applied_theme: None,
            filter: Filter::All,
            search: String::new(),
            selected: BTreeSet::new(),
            last_clicked: None,
            sort: (SortCol::Date, true),
            add_url: None,
            file_dlgs: Vec::new(),
            dlg_key: 0,
            progress: BTreeSet::new(),
            progress_details: BTreeSet::new(),
            progress_tab: Default::default(),
            open_when_done: BTreeSet::new(),
            in_tray: false,
            hwnd: 0,
            #[cfg(windows)]
            tray: None,
            tray_rx,
            tray_tx,
            last_tooltip: std::time::Instant::now(),
            opts: None,
            sched: None,
            about: false,
            ext_help: false,
            confirm_delete: None,
            complete: Vec::new(),
            quitting: false,
            start_minimized,
            first_frame: true,
            logo,
        }
    }

    fn t(&self, id: &'static str, en: &'static str) -> &'static str {
        tr(self.lang, id, en)
    }

    fn apply_theme(&mut self, ctx: &egui::Context) {
        let theme = self.eng.settings.lock().unwrap().theme;
        if self.applied_theme == Some(theme) {
            return;
        }
        self.applied_theme = Some(theme);
        let mut v = match theme {
            Theme::Dark => egui::Visuals::dark(),
            Theme::Light => egui::Visuals::light(),
        };
        v.selection.bg_fill = if theme == Theme::Dark {
            Color32::from_rgb(20, 90, 150)
        } else {
            Color32::from_rgb(190, 225, 250)
        };
        v.selection.stroke = Stroke::new(1.0_f32, if theme == Theme::Dark { Color32::WHITE } else { Color32::from_rgb(10, 60, 110) });
        v.hyperlink_color = ACCENT;
        if theme == Theme::Light {
            v.panel_fill = Color32::from_rgb(244, 246, 249);
            v.faint_bg_color = Color32::from_rgb(246, 249, 252);
            v.extreme_bg_color = Color32::WHITE;
        }
        v.window_rounding = egui::Rounding::same(8.0);
        ctx.set_visuals(v);
    }

    fn default_dir(&self, cat: Category) -> String {
        let s = self.eng.settings.lock().unwrap();
        if s.per_category_folder {
            Path::new(&s.download_dir).join(cat.folder()).to_string_lossy().to_string()
        } else {
            s.download_dir.clone()
        }
    }

    fn open_file_dialog(&mut self, url: String, name: Option<String>, size: Option<u64>, headers: ReqHeaders, from_browser: bool) {
        self.dlg_key += 1;
        let guess = name.clone().unwrap_or_else(|| engine::name_from_url(&url));
        let category = Category::from_name(&guess);
        let probe: Arc<Mutex<Option<Result<ProbeInfo, String>>>> = Arc::new(Mutex::new(None));
        {
            let probe = probe.clone();
            let agent = self.eng.agent();
            let url = url.clone();
            let h = headers.clone();
            std::thread::spawn(move || {
                let r = engine::probe(&agent, &url, &h).map(|p| ProbeInfo {
                    name: p.file_name,
                    size: p.size,
                    resumable: p.resumable,
                });
                *probe.lock().unwrap() = Some(r);
            });
        }
        let skip = from_browser && self.eng.settings.lock().unwrap().browser_skip_dialog;
        self.file_dlgs.push(FileInfoDlg {
            key: self.dlg_key,
            url,
            headers,
            name_edited: name.is_some(),
            file_name: guess,
            dir: self.default_dir(category),
            dir_edited: false,
            category,
            size,
            probe,
            probe_done: false,
            resumable: None,
            error: None,
            auto_start: skip,
        });
    }

    fn sorted_jobs(&self) -> Vec<(Arc<Job>, engine::JobMeta, u64)> {
        let q = self.search.to_lowercase();
        let mut v: Vec<(Arc<Job>, engine::JobMeta, u64)> = self
            .eng
            .all()
            .into_iter()
            .map(|j| {
                let m = j.meta();
                let d = j.downloaded();
                (j, m, d)
            })
            .filter(|(_, m, _)| match self.filter {
                Filter::All => true,
                Filter::Cat(c) => m.category == c,
                Filter::Unfinished => m.status != Status::Complete,
                Filter::Finished => m.status == Status::Complete,
                Filter::Queue => m.status == Status::Queued,
            })
            .filter(|(_, m, _)| q.is_empty() || m.file_name.to_lowercase().contains(&q) || m.url.to_lowercase().contains(&q))
            .collect();
        let (col, asc) = self.sort;
        v.sort_by(|a, b| {
            let o = match col {
                SortCol::Name => a.1.file_name.to_lowercase().cmp(&b.1.file_name.to_lowercase()),
                SortCol::Size => a.1.size.unwrap_or(0).cmp(&b.1.size.unwrap_or(0)),
                SortCol::Status => (a.1.status as u8).cmp(&(b.1.status as u8)),
                SortCol::Date => a.0.id.cmp(&b.0.id),
            };
            if asc {
                o
            } else {
                o.reverse()
            }
        });
        v
    }

    fn status_text(&self, m: &engine::JobMeta, downloaded: u64) -> String {
        let pct = m.size.filter(|s| *s > 0).map(|s| downloaded as f64 * 100.0 / s as f64);
        match m.status {
            Status::Complete => self.t("Selesai", "Complete").into(),
            Status::Downloading => match pct {
                Some(p) => format!("{:.2}%", p),
                None => fmt_size(downloaded),
            },
            Status::Connecting => self.t("Menghubungkan…", "Connecting…").into(),
            Status::Queued => self.t("Antrean", "Queued").into(),
            Status::Stopped => match pct {
                Some(p) if downloaded > 0 => format!("{} ({:.1}%)", self.t("Dihentikan", "Stopped"), p),
                _ => self.t("Dihentikan", "Stopped").into(),
            },
            Status::Error => self.t("Gagal", "Error").into(),
        }
    }

    // ------------------------------------------------------------------ actions
    fn resume_selected(&mut self) {
        let ids: Vec<u64> = self.selected.iter().copied().collect();
        for id in ids {
            self.eng.start(id);
            self.progress.insert(id);
        }
    }

    fn stop_selected(&mut self) {
        for id in self.selected.clone() {
            self.eng.stop(id);
        }
    }

    fn ask_delete(&mut self, ids: Vec<u64>) {
        if !ids.is_empty() {
            self.confirm_delete = Some((ids, false));
        }
    }

    fn open_job(&mut self, id: u64) {
        if let Some(j) = self.eng.find(id) {
            if j.status() == Status::Complete {
                platform::open_path(&j.final_path());
            } else {
                self.progress.insert(id);
            }
        }
    }

    fn clipboard_url() -> String {
        platform::clipboard_text()
            .map(|s| s.trim().to_string())
            .filter(|s| (s.starts_with("http://") || s.starts_with("https://")) && !s.contains(char::is_whitespace))
            .unwrap_or_default()
    }

    // ------------------------------------------------------------------ panels
    fn ui_menu(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("menu").show(ctx, |ui| {
            egui::menu::bar(ui, |ui| {
                ui.menu_button(self.t("Tugas", "Tasks"), |ui| {
                    if ui.button(self.t("Tambah URL baru…", "Add new download…")).clicked() {
                        self.add_url = Some(Self::clipboard_url());
                        ui.close_menu();
                    }
                    ui.separator();
                    if ui.button(self.t("Mulai antrean", "Start queue")).clicked() {
                        self.eng.start_queue();
                        ui.close_menu();
                    }
                    if ui.button(self.t("Hentikan antrean", "Stop queue")).clicked() {
                        self.eng.stop_queue();
                        ui.close_menu();
                    }
                    let mut sd = self.eng.shutdown_when_done.load(SeqCst);
                    if ui
                        .checkbox(&mut sd, self.t("Matikan PC setelah semua selesai", "Shut down PC when all done"))
                        .changed()
                    {
                        self.eng.shutdown_when_done.store(sd, SeqCst);
                        if !sd {
                            platform::cancel_shutdown();
                        }
                    }
                    ui.separator();
                    if ui.button(self.t("Keluar", "Exit")).clicked() {
                        self.quitting = true;
                        ui.close_menu();
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                });
                ui.menu_button(self.t("Unduhan", "Downloads"), |ui| {
                    let has = !self.selected.is_empty();
                    if ui.add_enabled(has, egui::Button::new(self.t("Lanjutkan", "Resume"))).clicked() {
                        self.resume_selected();
                        ui.close_menu();
                    }
                    if ui.add_enabled(has, egui::Button::new(self.t("Hentikan", "Stop"))).clicked() {
                        self.stop_selected();
                        ui.close_menu();
                    }
                    if ui.button(self.t("Hentikan semua", "Stop all")).clicked() {
                        self.eng.stop_all();
                        ui.close_menu();
                    }
                    ui.separator();
                    if ui.add_enabled(has, egui::Button::new(self.t("Hapus…", "Delete…"))).clicked() {
                        self.ask_delete(self.selected.iter().copied().collect());
                        ui.close_menu();
                    }
                    if ui.button(self.t("Hapus yang selesai", "Delete completed")).clicked() {
                        let ids = self.eng.all().iter().filter(|j| j.status() == Status::Complete).map(|j| j.id).collect();
                        self.ask_delete(ids);
                        ui.close_menu();
                    }
                    if ui.button(self.t("Pilih semua", "Select all")).clicked() {
                        self.selected = self.sorted_jobs().iter().map(|j| j.0.id).collect();
                        ui.close_menu();
                    }
                });
                ui.menu_button(self.t("Pengaturan", "Settings"), |ui| {
                    if ui.button(self.t("Opsi…", "Options…")).clicked() {
                        self.opts = Some((self.eng.settings.lock().unwrap().clone(), OptTab::General));
                        ui.close_menu();
                    }
                    if ui.button(self.t("Penjadwal…", "Scheduler…")).clicked() {
                        self.sched = Some(self.eng.settings.lock().unwrap().schedule.clone());
                        ui.close_menu();
                    }
                    ui.separator();
                    ui.menu_button(self.t("Bahasa", "Language"), |ui| {
                        let mut s = self.eng.settings.lock().unwrap();
                        let mut changed = ui.radio_value(&mut s.lang, Lang::Id, "Bahasa Indonesia").changed();
                        changed |= ui.radio_value(&mut s.lang, Lang::En, "English").changed();
                        if changed {
                            s.save();
                        }
                    });
                    ui.menu_button(self.t("Tema", "Theme"), |ui| {
                        let mut s = self.eng.settings.lock().unwrap();
                        let mut changed = ui.radio_value(&mut s.theme, Theme::Light, self.t("Terang", "Light")).changed();
                        changed |= ui.radio_value(&mut s.theme, Theme::Dark, self.t("Gelap", "Dark")).changed();
                        if changed {
                            s.save();
                        }
                    });
                });
                ui.menu_button(self.t("Bantuan", "Help"), |ui| {
                    if ui.button(self.t("Pasang ekstensi browser…", "Install browser extension…")).clicked() {
                        self.ext_help = true;
                        ui.close_menu();
                    }
                    if ui.button(self.t("Dukung developer (Saweria)", "Support the developer (Saweria)")).clicked() {
                        platform::open_url(SAWERIA);
                        ui.close_menu();
                    }
                    ui.separator();
                    if ui.button(self.t("Tentang Speed Download Manager", "About Speed Download Manager")).clicked() {
                        self.about = true;
                        ui.close_menu();
                    }
                });
            });
        });
    }

    fn tool_btn(ui: &mut egui::Ui, icon: Icon, label: &str, enabled: bool) -> bool {
        let font = FontId::proportional(12.0);
        let txt_col = if enabled { ui.visuals().text_color() } else { ui.visuals().weak_text_color() };
        let galley = ui.painter().layout_no_wrap(label.to_string(), font, txt_col);
        let w = (galley.size().x + 16.0).max(64.0);
        let (rect, resp) = ui.allocate_exact_size(vec2(w, 62.0), if enabled { Sense::click() } else { Sense::hover() });
        let p = ui.painter();
        if enabled && resp.hovered() {
            p.rect_filled(rect, 6.0, ui.visuals().widgets.hovered.weak_bg_fill);
            p.rect_stroke(rect, 6.0, Stroke::new(1.0_f32, ACCENT.gamma_multiply(0.6)));
        }
        let off = if enabled && resp.is_pointer_button_down_on() { 1.0 } else { 0.0 };
        let ic = Rect::from_center_size(pos2(rect.center().x, rect.top() + 21.0 + off), vec2(30.0, 30.0));
        icons::draw(p, ic, icon, enabled);
        p.galley(pos2(rect.center().x - galley.size().x / 2.0, rect.bottom() - 18.0), galley, txt_col);
        let resp = resp.on_hover_cursor(if enabled { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default });
        enabled && resp.clicked()
    }

    fn ui_toolbar(&mut self, ctx: &egui::Context) {
        let lang = self.lang;
        let has = !self.selected.is_empty();
        let sel: Vec<Arc<Job>> = self.selected.iter().filter_map(|id| self.eng.find(*id)).collect();
        let can_resume = sel.iter().any(|j| !j.running.load(SeqCst) && j.status() != Status::Complete);
        let can_stop = sel.iter().any(|j| j.running.load(SeqCst) || j.status() == Status::Queued);
        let any_running = self.eng.all().iter().any(|j| j.running.load(SeqCst));
        egui::TopBottomPanel::top("toolbar")
            .frame(egui::Frame::side_top_panel(&ctx.style()).inner_margin(egui::Margin::symmetric(8.0, 6.0)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    if Self::tool_btn(ui, Icon::Add, tr(lang, "Tambah URL", "Add URL"), true) {
                        self.add_url = Some(Self::clipboard_url());
                    }
                    if Self::tool_btn(ui, Icon::Resume, tr(lang, "Lanjutkan", "Resume"), can_resume) {
                        self.resume_selected();
                    }
                    if Self::tool_btn(ui, Icon::Stop, tr(lang, "Hentikan", "Stop"), can_stop) {
                        self.stop_selected();
                    }
                    if Self::tool_btn(ui, Icon::StopAll, tr(lang, "Hentikan Semua", "Stop All"), any_running) {
                        self.eng.stop_all();
                    }
                    ui.add_space(6.0);
                    ui.separator();
                    if Self::tool_btn(ui, Icon::Delete, tr(lang, "Hapus", "Delete"), has) {
                        self.ask_delete(self.selected.iter().copied().collect());
                    }
                    if Self::tool_btn(ui, Icon::DeleteDone, tr(lang, "Hapus Selesai", "Delete Completed"), true) {
                        let ids = self.eng.all().iter().filter(|j| j.status() == Status::Complete).map(|j| j.id).collect();
                        self.ask_delete(ids);
                    }
                    ui.add_space(6.0);
                    ui.separator();
                    if Self::tool_btn(ui, Icon::Options, tr(lang, "Opsi", "Options"), true) {
                        self.opts = Some((self.eng.settings.lock().unwrap().clone(), OptTab::General));
                    }
                    if Self::tool_btn(ui, Icon::Scheduler, tr(lang, "Penjadwal", "Scheduler"), true) {
                        self.sched = Some(self.eng.settings.lock().unwrap().schedule.clone());
                    }
                    if Self::tool_btn(ui, Icon::StartQueue, tr(lang, "Mulai Antrean", "Start Queue"), true) {
                        self.eng.start_queue();
                    }
                    if Self::tool_btn(ui, Icon::StopQueue, tr(lang, "Stop Antrean", "Stop Queue"), true) {
                        self.eng.stop_queue();
                    }
                    ui.add_space(6.0);
                    ui.separator();
                    if Self::tool_btn(ui, Icon::Browser, tr(lang, "Ekstensi", "Extension"), true) {
                        self.ext_help = true;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if let Some(l) = &self.logo {
                            ui.add(egui::Image::new(l).fit_to_exact_size(vec2(40.0, 40.0)));
                        }
                    });
                });
            });
    }

    fn ui_status(&mut self, ctx: &egui::Context) {
        let jobs = self.eng.all();
        let active = jobs.iter().filter(|j| j.running.load(SeqCst)).count();
        let total_speed: f64 = jobs.iter().map(|j| j.speed()).sum();
        let lim = self.eng.settings.lock().unwrap().speed_limit_kb;
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(format!("{}: {}", self.t("Aktif", "Active"), active));
                ui.separator();
                ui.label(format!("{}: {}", self.t("Kecepatan total", "Total speed"), if total_speed > 0.0 { fmt_speed(total_speed) } else { "0 B/s".into() }));
                if lim > 0 {
                    ui.separator();
                    ui.label(RichText::new(format!("{} {} KB/s", self.t("Dibatasi", "Limited to"), lim)).color(ORANGE));
                }
                if self.eng.shutdown_when_done.load(SeqCst) {
                    ui.separator();
                    ui.label(RichText::new(self.t("PC akan mati setelah selesai", "PC will shut down when done")).color(Color32::from_rgb(220, 60, 60)));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.link("@karfeedd").clicked() {
                        platform::open_url(INSTAGRAM);
                    }
                    ui.separator();
                    let (txt, col) = if self.server_ok {
                        (self.t("Integrasi browser: aktif", "Browser integration: on"), Color32::from_rgb(46, 160, 67))
                    } else {
                        (self.t("Integrasi browser: port dipakai aplikasi lain", "Browser integration: port busy"), Color32::from_rgb(220, 60, 60))
                    };
                    let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 4.5, col);
                    ui.label(txt);
                });
            });
        });
    }

    fn ui_categories(&mut self, ctx: &egui::Context) {
        let jobs: Vec<engine::JobMeta> = self.eng.all().iter().map(|j| j.meta()).collect();
        let lang = self.lang;
        egui::SidePanel::left("cats").resizable(true).default_width(190.0).width_range(150.0..=320.0).show(ctx, |ui| {
            ui.add_space(6.0);
            ui.label(RichText::new(tr(lang, "KATEGORI", "CATEGORIES")).small().weak());
            ui.add_space(2.0);
            let mut item = |ui: &mut egui::Ui, f: Filter, label: String, indent: f32, color: Color32, count: usize, current: &mut Filter| {
                let h = 24.0;
                let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click());
                let selected = *current == f;
                let p = ui.painter();
                if selected {
                    p.rect_filled(rect, 4.0, ui.visuals().selection.bg_fill);
                } else if resp.hovered() {
                    p.rect_filled(rect, 4.0, ui.visuals().widgets.hovered.weak_bg_fill);
                }
                let ic = Rect::from_min_size(pos2(rect.left() + 6.0 + indent, rect.center().y - 8.0), vec2(16.0, 16.0));
                icons::folder_glyph(p, ic, color);
                let tc = if selected { ui.visuals().selection.stroke.color } else { ui.visuals().text_color() };
                p.text(pos2(ic.right() + 7.0, rect.center().y), Align2::LEFT_CENTER, label, FontId::proportional(13.5), tc);
                if count > 0 {
                    p.text(pos2(rect.right() - 8.0, rect.center().y), Align2::RIGHT_CENTER, count.to_string(), FontId::proportional(11.5), ui.visuals().weak_text_color());
                }
                if resp.clicked() {
                    *current = f;
                }
            };
            let mut cur = self.filter;
            item(ui, Filter::All, tr(lang, "Semua Unduhan", "All Downloads").into(), 0.0, Color32::from_rgb(240, 180, 40), jobs.len(), &mut cur);
            for c in CATEGORIES {
                let n = jobs.iter().filter(|m| m.category == c).count();
                item(ui, Filter::Cat(c), c.label(lang).into(), 16.0, icons::category_color(c), n, &mut cur);
            }
            ui.add_space(4.0);
            let un = jobs.iter().filter(|m| m.status != Status::Complete).count();
            let fin = jobs.iter().filter(|m| m.status == Status::Complete).count();
            let qn = jobs.iter().filter(|m| m.status == Status::Queued).count();
            item(ui, Filter::Unfinished, tr(lang, "Belum Selesai", "Unfinished").into(), 0.0, ORANGE, un, &mut cur);
            item(ui, Filter::Finished, tr(lang, "Selesai", "Finished").into(), 0.0, Color32::from_rgb(46, 160, 67), fin, &mut cur);
            item(ui, Filter::Queue, tr(lang, "Antrean", "Queue").into(), 0.0, Color32::from_rgb(63, 81, 181), qn, &mut cur);
            self.filter = cur;
        });
    }

    fn ui_table(&mut self, ctx: &egui::Context) {
        let rows = self.sorted_jobs();
        let lang = self.lang;
        let selected = self.selected.clone();
        let sort = self.sort;
        let mut acts: Vec<Act> = Vec::new();
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.horizontal(|ui| {
                let title = match self.filter {
                    Filter::All => tr(lang, "Semua Unduhan", "All Downloads").to_string(),
                    Filter::Cat(c) => c.label(lang).to_string(),
                    Filter::Unfinished => tr(lang, "Belum Selesai", "Unfinished").to_string(),
                    Filter::Finished => tr(lang, "Selesai", "Finished").to_string(),
                    Filter::Queue => tr(lang, "Antrean", "Queue").to_string(),
                };
                ui.heading(RichText::new(title).size(16.0));
                ui.label(RichText::new(format!("({})", rows.len())).weak());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.search)
                            .hint_text(tr(lang, "🔍 Cari berkas…", "🔍 Search files…"))
                            .desired_width(200.0),
                    );
                });
            });
            ui.add_space(2.0);
            if rows.is_empty() {
                ui.add_space(60.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new(tr(lang, "Belum ada unduhan di sini", "No downloads here yet")).size(16.0).weak());
                    ui.add_space(6.0);
                    ui.label(RichText::new(tr(
                        lang,
                        "Klik \"Tambah URL\", tekan Ctrl+V, atau unduh dari browser yang sudah memasang ekstensi.",
                        "Click \"Add URL\", press Ctrl+V, or download from a browser with the extension installed.",
                    )).weak());
                });
                return;
            }
            let arrow = |c: SortCol| if sort.0 == c { if sort.1 { " ^" } else { " v" } } else { "" };
            let avail = ui.available_width();
            TableBuilder::new(ui)
                .striped(true)
                .resizable(true)
                .sense(Sense::click())
                .cell_layout(Layout::left_to_right(Align::Center))
                .column(Column::initial((avail * 0.30).max(200.0)).at_least(120.0).clip(true))
                .column(Column::initial(90.0).at_least(60.0))
                .column(Column::initial(130.0).at_least(80.0).clip(true))
                .column(Column::initial(80.0).at_least(50.0))
                .column(Column::initial(95.0).at_least(60.0))
                .column(Column::initial(120.0).at_least(80.0))
                .column(Column::remainder().at_least(80.0).clip(true))
                .header(24.0, |mut h| {
                    let mut head = |h: &mut egui_extras::TableRow, txt: String, col: Option<SortCol>| {
                        h.col(|ui| {
                            let r = ui.add(egui::Label::new(RichText::new(txt).strong()).sense(if col.is_some() { Sense::click() } else { Sense::hover() }));
                            if let Some(c) = col {
                                if r.clicked() {
                                    acts.push(Act::Sort(c));
                                }
                            }
                        });
                    };
                    head(&mut h, format!("{}{}", tr(lang, "Nama Berkas", "File Name"), arrow(SortCol::Name)), Some(SortCol::Name));
                    head(&mut h, format!("{}{}", tr(lang, "Ukuran", "Size"), arrow(SortCol::Size)), Some(SortCol::Size));
                    head(&mut h, format!("{}{}", tr(lang, "Status", "Status"), arrow(SortCol::Status)), Some(SortCol::Status));
                    head(&mut h, tr(lang, "Sisa Waktu", "Time Left").into(), None);
                    head(&mut h, tr(lang, "Kecepatan", "Transfer Rate").into(), None);
                    head(&mut h, format!("{}{}", tr(lang, "Tanggal", "Date"), arrow(SortCol::Date)), Some(SortCol::Date));
                    head(&mut h, tr(lang, "Keterangan", "Description").into(), None);
                })
                .body(|body| {
                    body.rows(26.0, rows.len(), |mut row| {
                        let (job, m, dl) = &rows[row.index()];
                        let id = job.id;
                        row.set_selected(selected.contains(&id));
                        let speed = job.speed();
                        let frac = m.size.filter(|s| *s > 0).map(|s| (*dl as f32 / s as f32).clamp(0.0, 1.0));
                        row.col(|ui| {
                            let (r, _) = ui.allocate_exact_size(vec2(16.0, 18.0), Sense::hover());
                            icons::file_glyph(ui.painter(), r, icons::category_color(m.category));
                            if m.status == Status::Complete {
                                ui.painter().circle_filled(r.right_bottom() - vec2(1.0, 2.0), 4.0, Color32::from_rgb(46, 160, 67));
                            }
                            ui.label(&m.file_name);
                        });
                        row.col(|ui| {
                            ui.label(m.size.map(fmt_size).unwrap_or_else(|| if *dl > 0 { fmt_size(*dl) } else { String::new() }));
                        });
                        row.col(|ui| {
                            let txt = self.status_text(m, *dl);
                            let col = match m.status {
                                Status::Complete => Color32::from_rgb(46, 160, 67),
                                Status::Error => Color32::from_rgb(220, 60, 60),
                                Status::Downloading | Status::Connecting => ACCENT,
                                _ => ui.visuals().text_color(),
                            };
                            if let (Some(f), true) = (frac, m.status != Status::Complete && *dl > 0) {
                                let w = ui.available_width().min(120.0);
                                let (r, _) = ui.allocate_exact_size(vec2(w, 18.0), Sense::hover());
                                let p = ui.painter();
                                p.rect_filled(r.shrink2(vec2(0.0, 2.0)), 3.0, ui.visuals().extreme_bg_color);
                                let mut fr = r.shrink2(vec2(0.0, 2.0));
                                fr.set_width(fr.width() * f);
                                p.rect_filled(fr, 3.0, if m.status == Status::Downloading { ACCENT.gamma_multiply(0.35) } else { Color32::from_gray(150).gamma_multiply(0.35) });
                                p.text(r.left_center() + vec2(4.0, 0.0), Align2::LEFT_CENTER, txt, FontId::proportional(12.5), col);
                            } else {
                                ui.label(RichText::new(txt).color(col));
                            }
                        });
                        row.col(|ui| {
                            if m.status == Status::Downloading && speed > 0.0 {
                                if let Some(s) = m.size {
                                    ui.label(fmt_eta(s.saturating_sub(*dl) as f64 / speed));
                                }
                            }
                        });
                        row.col(|ui| {
                            if m.status == Status::Downloading {
                                ui.label(fmt_speed(speed));
                            }
                        });
                        row.col(|ui| {
                            ui.label(fmt_date(m.completed.unwrap_or(m.added)));
                        });
                        row.col(|ui| {
                            if m.status == Status::Error && !m.error.is_empty() {
                                ui.label(RichText::new(&m.error).color(Color32::from_rgb(220, 60, 60)));
                            } else {
                                ui.label(RichText::new(&m.url).weak());
                            }
                        });
                        let resp = row.response();
                        if resp.clicked() {
                            let (ctrl, shift) = resp.ctx.input(|i| (i.modifiers.command, i.modifiers.shift));
                            acts.push(Act::Click(id, ctrl, shift));
                        }
                        if resp.double_clicked() {
                            acts.push(Act::Open(id));
                        }
                        if resp.secondary_clicked() {
                            acts.push(Act::Ctx(id));
                        }
                        resp.context_menu(|ui| {
                            let running = job.running.load(SeqCst);
                            if m.status == Status::Complete {
                                if ui.button(tr(lang, "Buka", "Open")).clicked() {
                                    acts.push(Act::Open(id));
                                    ui.close_menu();
                                }
                            } else if ui.button(tr(lang, "Lihat progres", "Show progress")).clicked() {
                                acts.push(Act::Progress(id));
                                ui.close_menu();
                            }
                            if ui.button(tr(lang, "Buka folder", "Open folder")).clicked() {
                                acts.push(Act::Folder(id));
                                ui.close_menu();
                            }
                            ui.separator();
                            if ui.add_enabled(!running && m.status != Status::Complete, egui::Button::new(tr(lang, "Lanjutkan", "Resume"))).clicked() {
                                acts.push(Act::Resume);
                                ui.close_menu();
                            }
                            if ui.add_enabled(running || m.status == Status::Queued, egui::Button::new(tr(lang, "Hentikan", "Stop"))).clicked() {
                                acts.push(Act::Stop);
                                ui.close_menu();
                            }
                            if ui.add_enabled(!running, egui::Button::new(tr(lang, "Unduh ulang dari awal", "Redownload from start"))).clicked() {
                                acts.push(Act::Redownload(id));
                                ui.close_menu();
                            }
                            ui.separator();
                            if ui.button(tr(lang, "Salin alamat (URL)", "Copy address (URL)")).clicked() {
                                acts.push(Act::CopyUrl(id));
                                ui.close_menu();
                            }
                            if ui.button(tr(lang, "Hapus…", "Delete…")).clicked() {
                                acts.push(Act::Delete);
                                ui.close_menu();
                            }
                        });
                    });
                });
        });

        let visible: Vec<u64> = rows.iter().map(|r| r.0.id).collect();
        for a in acts {
            match a {
                Act::Click(id, ctrl, shift) => {
                    if ctrl {
                        if !self.selected.remove(&id) {
                            self.selected.insert(id);
                        }
                    } else if shift && self.last_clicked.is_some() {
                        let a = visible.iter().position(|x| Some(*x) == self.last_clicked);
                        let b = visible.iter().position(|x| *x == id);
                        if let (Some(a), Some(b)) = (a, b) {
                            let (lo, hi) = (a.min(b), a.max(b));
                            self.selected = visible[lo..=hi].iter().copied().collect();
                        }
                    } else {
                        self.selected = [id].into_iter().collect();
                    }
                    if !shift {
                        self.last_clicked = Some(id);
                    }
                }
                Act::Ctx(id) => {
                    if !self.selected.contains(&id) {
                        self.selected = [id].into_iter().collect();
                        self.last_clicked = Some(id);
                    }
                }
                Act::Open(id) => self.open_job(id),
                Act::Progress(id) => {
                    self.progress.insert(id);
                }
                Act::Resume => self.resume_selected(),
                Act::Stop => self.stop_selected(),
                Act::Delete => self.ask_delete(self.selected.iter().copied().collect()),
                Act::Folder(id) => {
                    if let Some(j) = self.eng.find(id) {
                        let dir = PathBuf::from(j.meta().save_dir);
                        platform::show_in_folder(&j.final_path(), &dir);
                    }
                }
                Act::CopyUrl(id) => {
                    if let Some(j) = self.eng.find(id) {
                        platform::set_clipboard(&j.meta().url);
                    }
                }
                Act::Redownload(id) => {
                    self.eng.reset(id);
                    self.eng.start(id);
                    self.progress.insert(id);
                }
                Act::Sort(c) => {
                    if self.sort.0 == c {
                        self.sort.1 = !self.sort.1;
                    } else {
                        self.sort = (c, true);
                    }
                }
            }
        }
    }

    // ------------------------------------------------------------------ windows
    fn win_add_url(&mut self, ctx: &egui::Context) {
        let Some(mut url) = self.add_url.take() else { return };
        let mut open = true;
        let mut ok = false;
        let mut cancel = false;
        egui::Window::new(self.t("Tambah URL baru", "Add new download"))
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, -60.0))
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(self.t("Alamat (URL) berkas yang ingin diunduh:", "Address (URL) of the file to download:"));
                let r = ui.add(egui::TextEdit::singleline(&mut url).desired_width(460.0).hint_text("https://…"));
                r.request_focus();
                if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    ok = true;
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let valid = url.trim().starts_with("http://") || url.trim().starts_with("https://");
                    if ui.add_enabled(valid, egui::Button::new(RichText::new("  OK  ").strong())).clicked() {
                        ok = true;
                    }
                    if ui.button(self.t("Batal", "Cancel")).clicked() {
                        cancel = true;
                    }
                });
            });
        let u = url.trim().to_string();
        if ok && (u.starts_with("http://") || u.starts_with("https://")) {
            self.open_file_dialog(u, None, None, ReqHeaders::default(), false);
        } else if open && !cancel {
            self.add_url = Some(url);
        }
    }

    fn popup_pos(ctx: &egui::Context, size: [f32; 2], slot: u64) -> egui::Pos2 {
        let mon = ctx.input(|i| i.viewport().monitor_size).unwrap_or(vec2(1366.0, 768.0));
        let off = (slot % 8) as f32 * 28.0;
        pos2(((mon.x - size[0]) / 2.0 + off).max(0.0), ((mon.y - size[1]) / 2.0 - 40.0 + off).max(0.0))
    }

    fn win_file_info(&mut self, ctx: &egui::Context) {
        let lang = self.lang;
        let mut finished: Vec<(u64, bool)> = Vec::new();
        let mut cancelled: Vec<u64> = Vec::new();
        let settings = self.eng.settings.lock().unwrap().clone();
        for idx in 0..self.file_dlgs.len() {
            let size = [580.0, 245.0];
            let pos = Self::popup_pos(ctx, size, self.file_dlgs[idx].key);
            let d = &mut self.file_dlgs[idx];
            if !d.probe_done {
                if let Some(r) = d.probe.lock().unwrap().take() {
                    d.probe_done = true;
                    match r {
                        Ok(p) => {
                            if !d.name_edited {
                                if let Some(n) = p.name {
                                    d.file_name = n;
                                    let c = Category::from_name(&d.file_name);
                                    d.category = c;
                                    if !d.dir_edited {
                                        d.dir = dir_for(&settings, c);
                                    }
                                }
                            }
                            if p.size.is_some() {
                                d.size = p.size;
                            }
                            d.resumable = Some(p.resumable);
                        }
                        Err(e) => d.error = Some(e),
                    }
                } else {
                    ctx.request_repaint_after(Duration::from_millis(150));
                }
            }
            if d.auto_start && d.probe_done && d.error.is_none() {
                finished.push((d.key, true));
                continue;
            }
            let key = d.key;
            let builder = popup_builder(tr(lang, "Info Berkas Unduhan", "Download File Info").to_string(), size, pos, true);
            let closed = popup(ctx, egui::ViewportId::from_hash_of(("fileinfo", key)), builder, |ui| {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(26.0, 32.0), Sense::hover());
                    icons::file_glyph(ui.painter(), r, icons::category_color(d.category));
                    ui.vertical(|ui| {
                        ui.label(RichText::new(&d.file_name).strong().size(15.0));
                        ui.label(RichText::new(short(&d.url, 80)).weak().small()).on_hover_text(&d.url);
                    });
                });
                ui.separator();
                egui::Grid::new(("fi_grid", key)).num_columns(2).spacing([10.0, 8.0]).show(ui, |ui| {
                    ui.label(tr(lang, "Kategori", "Category"));
                    let before = d.category;
                    egui::ComboBox::from_id_salt(("cat", key))
                        .selected_text(d.category.label(lang))
                        .show_ui(ui, |ui| {
                            for c in CATEGORIES {
                                ui.selectable_value(&mut d.category, c, c.label(lang));
                            }
                        });
                    if before != d.category && !d.dir_edited {
                        d.dir = dir_for(&settings, d.category);
                    }
                    ui.end_row();
                    ui.label(tr(lang, "Simpan di", "Save to"));
                    ui.horizontal(|ui| {
                        if ui.add(egui::TextEdit::singleline(&mut d.dir).desired_width(400.0)).changed() {
                            d.dir_edited = true;
                        }
                        if ui.button("…").on_hover_text(tr(lang, "Pilih folder", "Choose folder")).clicked() {
                            if let Some(p) = platform::pick_folder(&d.dir) {
                                d.dir = p;
                                d.dir_edited = true;
                            }
                        }
                    });
                    ui.end_row();
                    ui.label(tr(lang, "Nama berkas", "File name"));
                    if ui.add(egui::TextEdit::singleline(&mut d.file_name).desired_width(400.0)).changed() {
                        d.name_edited = true;
                    }
                    ui.end_row();
                    ui.label(tr(lang, "Ukuran", "Size"));
                    ui.horizontal(|ui| {
                        if !d.probe_done && d.size.is_none() {
                            ui.spinner();
                            ui.label(tr(lang, "Mengecek…", "Checking…"));
                        } else {
                            ui.label(RichText::new(d.size.map(fmt_size).unwrap_or_else(|| tr(lang, "Tidak diketahui", "Unknown").into())).strong());
                        }
                        match d.resumable {
                            Some(true) => {
                                ui.label(RichText::new(tr(lang, "✔ Bisa dijeda & dilanjutkan", "✔ Resume supported")).color(Color32::from_rgb(46, 160, 67)));
                            }
                            Some(false) => {
                                ui.label(RichText::new(tr(lang, "⚠ Tidak bisa dilanjutkan (1 koneksi)", "⚠ No resume (single connection)")).color(ORANGE));
                            }
                            None => {}
                        }
                    });
                    ui.end_row();
                });
                if let Some(e) = &d.error {
                    ui.colored_label(Color32::from_rgb(220, 60, 60), format!("{}: {}", tr(lang, "Gagal mengecek berkas", "Could not check the file"), e));
                }
                ui.add_space(6.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let ok = !d.file_name.trim().is_empty() && !d.dir.trim().is_empty();
                    if ui.button(tr(lang, "Batal", "Cancel")).clicked() {
                        cancelled.push(key);
                    }
                    if ui.add_enabled(ok, egui::Button::new(tr(lang, "Unduh Nanti", "Download Later"))).clicked() {
                        finished.push((key, false));
                    }
                    if ui
                        .add_enabled(ok, egui::Button::new(RichText::new(tr(lang, "  Mulai Unduh  ", "  Start Download  ")).strong().color(Color32::WHITE)).fill(ACCENT))
                        .clicked()
                    {
                        finished.push((key, true));
                    }
                });
            });
            if closed {
                cancelled.push(key);
            }
        }
        for (key, start_now) in finished {
            if let Some(pos) = self.file_dlgs.iter().position(|d| d.key == key) {
                let d = self.file_dlgs.remove(pos);
                let id = self.eng.add(d.url, d.file_name, d.dir, d.size, d.headers, start_now);
                self.selected = [id].into_iter().collect();
                if start_now {
                    self.progress.insert(id);
                }
            }
        }
        self.file_dlgs.retain(|d| !cancelled.contains(&d.key));
    }

    fn segment_bar(ui: &mut egui::Ui, job: &Job, size: Option<u64>) {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 16.0), Sense::hover());
        let p = ui.painter();
        p.rect_filled(rect, 2.0, ui.visuals().extreme_bg_color);
        if let Some(size) = size.filter(|s| *s > 0) {
            let w = rect.width() as f64;
            for s in job.segments.lock().unwrap().iter() {
                let x0 = rect.left() + (s.start as f64 / size as f64 * w) as f32;
                let x1 = x0 + (s.done_clamped() as f64 / size as f64 * w) as f32;
                if x1 > x0 {
                    p.rect_filled(Rect::from_x_y_ranges(x0..=x1, rect.y_range()), 0.0, ACCENT);
                }
                if s.active.load(SeqCst) {
                    p.line_segment([pos2(x1, rect.top()), pos2(x1, rect.bottom())], Stroke::new(2.0_f32, ORANGE));
                }
            }
        }
        p.rect_stroke(rect, 2.0, Stroke::new(1.0_f32, ui.visuals().widgets.noninteractive.bg_stroke.color));
    }

    fn win_progress(&mut self, ctx: &egui::Context) {
        let lang = self.lang;
        let mut close: Vec<u64> = Vec::new();
        let mut toggle: Vec<u64> = Vec::new();
        let mut tabs: Vec<(u64, u8)> = Vec::new();
        let mut open_done: Vec<(u64, bool)> = Vec::new();
        for id in self.progress.clone() {
            let Some(job) = self.eng.find(id) else {
                close.push(id);
                continue;
            };
            let m = job.meta();
            let dl = job.downloaded();
            let speed = job.speed();
            let running = job.running.load(SeqCst);
            let frac = m.size.filter(|s| *s > 0).map(|s| (dl as f32 / s as f32).clamp(0.0, 1.0));
            let pct_title = frac.map(|f| format!("{:.0}% ", f * 100.0)).unwrap_or_default();
            let details = self.progress_details.contains(&id);
            let mut tab = self.progress_tab.get(&id).copied().unwrap_or(0);
            let mut want_open = self.open_when_done.contains(&id);
            let size = [540.0, if details { 540.0 } else { 300.0 }];
            let pos = Self::popup_pos(ctx, [540.0, 300.0], id);
            let builder = popup_builder(format!("{}{}", pct_title, m.file_name), size, pos, false);
            let this = &*self;
            let closed = popup(ctx, egui::ViewportId::from_hash_of(("progress", id)), builder, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut tab, 0, tr(lang, "Status unduhan", "Download status"));
                    ui.selectable_value(&mut tab, 1, tr(lang, "Batas kecepatan", "Speed limiter"));
                    ui.selectable_value(&mut tab, 2, tr(lang, "Saat selesai", "On completion"));
                });
                ui.separator();
                match tab {
                    1 => {
                        let mut s = this.eng.settings.lock().unwrap();
                        let mut on = s.speed_limit_kb > 0;
                        let mut changed = ui.checkbox(&mut on, tr(lang, "Batasi kecepatan unduhan", "Limit download speed")).changed();
                        if changed {
                            s.speed_limit_kb = if on { 1024 } else { 0 };
                        }
                        ui.horizontal(|ui| {
                            ui.label(tr(lang, "Kecepatan maksimal", "Maximum speed"));
                            changed |= ui
                                .add_enabled(on, egui::DragValue::new(&mut s.speed_limit_kb).range(0..=1_000_000).suffix(" KB/s").speed(16.0))
                                .changed();
                        });
                        ui.label(RichText::new(tr(lang, "Berlaku untuk semua unduhan yang sedang berjalan.", "Applies to all running downloads.")).small().weak());
                        if changed {
                            s.save();
                            let kb = s.speed_limit_kb;
                            drop(s);
                            this.eng.limiter.rate.store(kb * 1024, SeqCst);
                        }
                    }
                    2 => {
                        ui.checkbox(&mut want_open, tr(lang, "Buka berkas setelah unduhan selesai", "Open the file when the download finishes"));
                        let mut sd = this.eng.shutdown_when_done.load(SeqCst);
                        if ui.checkbox(&mut sd, tr(lang, "Matikan komputer setelah semua unduhan selesai", "Shut down the computer when all downloads finish")).changed() {
                            this.eng.shutdown_when_done.store(sd, SeqCst);
                            if !sd {
                                platform::cancel_shutdown();
                            }
                        }
                        let mut s = this.eng.settings.lock().unwrap();
                        if ui.checkbox(&mut s.show_complete_dialog, tr(lang, "Tampilkan jendela \"Unduhan selesai\"", "Show the \"Download complete\" window")).changed() {
                            s.save();
                        }
                    }
                    _ => {
                        egui::Grid::new(("pg", id)).num_columns(2).spacing([14.0, 5.0]).show(ui, |ui| {
                            ui.label(RichText::new("URL").weak());
                            ui.label(short(&m.url, 60)).on_hover_text(&m.url);
                            ui.end_row();
                            ui.label(RichText::new(tr(lang, "Status", "Status")).weak());
                            let st = match m.status {
                                Status::Downloading => tr(lang, "Menerima data…", "Receiving data…").to_string(),
                                Status::Error => format!("{} — {}", tr(lang, "Gagal", "Error"), m.error),
                                _ => this.status_text(&m, dl),
                            };
                            ui.label(st);
                            ui.end_row();
                            ui.label(RichText::new(tr(lang, "Ukuran berkas", "File size")).weak());
                            ui.label(m.size.map(fmt_size).unwrap_or_else(|| tr(lang, "Tidak diketahui", "Unknown").into()));
                            ui.end_row();
                            ui.label(RichText::new(tr(lang, "Terunduh", "Downloaded")).weak());
                            ui.label(match frac {
                                Some(f) => format!("{} ({:.2}%)", fmt_size(dl), f * 100.0),
                                None => fmt_size(dl),
                            });
                            ui.end_row();
                            ui.label(RichText::new(tr(lang, "Kecepatan", "Transfer rate")).weak());
                            ui.label(fmt_speed(speed));
                            ui.end_row();
                            ui.label(RichText::new(tr(lang, "Sisa waktu", "Time left")).weak());
                            ui.label(match (m.size, speed > 0.0) {
                                (Some(s), true) => fmt_eta(s.saturating_sub(dl) as f64 / speed),
                                _ => String::new(),
                            });
                            ui.end_row();
                            ui.label(RichText::new(tr(lang, "Bisa dilanjutkan", "Resume capability")).weak());
                            ui.label(if m.resumable { tr(lang, "Ya", "Yes") } else { tr(lang, "Tidak", "No") });
                            ui.end_row();
                        });
                        ui.add_space(6.0);
                        let pb = egui::ProgressBar::new(frac.unwrap_or(0.0)).desired_height(20.0).fill(ACCENT);
                        ui.add(match frac {
                            Some(f) => pb.text(format!("{:.1}%", f * 100.0)),
                            None => pb.animate(running),
                        });
                    }
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let lbl = if details { tr(lang, "<< Sembunyikan detail", "<< Hide details") } else { tr(lang, "Tampilkan detail >>", "Show details >>") };
                    if ui.button(lbl).clicked() {
                        toggle.push(id);
                        tab = 0;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if m.status == Status::Complete {
                            if ui.button(tr(lang, "Tutup", "Close")).clicked() {
                                close.push(id);
                            }
                            if ui.button(tr(lang, "Buka", "Open")).clicked() {
                                platform::open_path(&job.final_path());
                            }
                        } else {
                            if ui.button(tr(lang, "Batal", "Cancel")).clicked() {
                                this.eng.stop(id);
                                close.push(id);
                            }
                            if running || m.status == Status::Queued {
                                if ui.button(tr(lang, "  Jeda  ", "  Pause  ")).clicked() {
                                    this.eng.stop(id);
                                }
                            } else if ui.add(egui::Button::new(RichText::new(tr(lang, "Lanjutkan", "Resume")).color(Color32::WHITE)).fill(ACCENT)).clicked() {
                                this.eng.start(id);
                            }
                        }
                    });
                });
                if details {
                    ui.separator();
                    ui.label(RichText::new(tr(lang, "Bagian yang diunduh per koneksi", "Downloaded parts per connection")).small().weak());
                    Self::segment_bar(ui, &job, m.size);
                    ui.add_space(4.0);
                    let segs: Vec<Arc<engine::Segment>> = job.segments.lock().unwrap().clone();
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                        egui::Grid::new(("segs", id)).striped(true).num_columns(3).min_col_width(70.0).show(ui, |ui| {
                            ui.strong("N.");
                            ui.strong(tr(lang, "Terunduh", "Downloaded"));
                            ui.strong(tr(lang, "Info", "Info"));
                            ui.end_row();
                            for (i, s) in segs.iter().enumerate() {
                                ui.label(format!("{}", i + 1));
                                ui.label(fmt_size(s.done_clamped()));
                                let info = match s.state.load(SeqCst) {
                                    engine::SEG_CONNECTING => tr(lang, "Menghubungkan…", "Connecting…"),
                                    engine::SEG_RECEIVING => tr(lang, "Menerima data…", "Receiving data…"),
                                    engine::SEG_DONE => tr(lang, "Selesai", "Done"),
                                    engine::SEG_RETRY => tr(lang, "Mencoba lagi…", "Retrying…"),
                                    _ => "",
                                };
                                ui.label(info);
                                ui.end_row();
                            }
                        });
                    });
                }
            });
            if closed {
                close.push(id);
            }
            tabs.push((id, tab));
            open_done.push((id, want_open));
        }
        for (id, t) in tabs {
            self.progress_tab.insert(id, t);
        }
        for (id, w) in open_done {
            if w {
                self.open_when_done.insert(id);
            } else {
                self.open_when_done.remove(&id);
            }
        }
        for id in toggle {
            if !self.progress_details.remove(&id) {
                self.progress_details.insert(id);
            }
        }
        for id in close {
            self.progress.remove(&id);
        }
    }

    fn win_complete(&mut self, ctx: &egui::Context) {
        let lang = self.lang;
        let mut close = Vec::new();
        for id in self.complete.clone() {
            let Some(job) = self.eng.find(id) else {
                close.push(id);
                continue;
            };
            let m = job.meta();
            let size = [480.0, 125.0];
            let pos = Self::popup_pos(ctx, size, id);
            let builder = popup_builder(tr(lang, "Unduhan selesai", "Download complete").to_string(), size, pos, true);
            let logo = self.logo.clone();
            let closed = popup(ctx, egui::ViewportId::from_hash_of(("done", id)), builder, |ui| {
                ui.horizontal(|ui| {
                    if let Some(l) = &logo {
                        ui.add(egui::Image::new(l).fit_to_exact_size(vec2(48.0, 48.0)));
                    }
                    ui.vertical(|ui| {
                        ui.label(RichText::new(tr(lang, "Unduhan selesai", "Download complete")).color(Color32::from_rgb(46, 160, 67)).strong());
                        ui.label(RichText::new(&m.file_name).strong().size(15.0));
                        ui.label(RichText::new(format!("{}  •  {}", m.size.map(fmt_size).unwrap_or_default(), m.save_dir)).weak().small());
                    });
                });
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui.add(egui::Button::new(RichText::new(tr(lang, "  Buka  ", "  Open  ")).color(Color32::WHITE).strong()).fill(ACCENT)).clicked() {
                        platform::open_path(&job.final_path());
                        close.push(id);
                    }
                    if ui.button(tr(lang, "Buka folder", "Open folder")).clicked() {
                        platform::show_in_folder(&job.final_path(), Path::new(&m.save_dir));
                        close.push(id);
                    }
                    if ui.button(tr(lang, "Tutup", "Close")).clicked() {
                        close.push(id);
                    }
                });
            });
            if closed {
                close.push(id);
            }
        }
        self.complete.retain(|id| !close.contains(id));
    }

    fn win_delete(&mut self, ctx: &egui::Context) {
        let Some((ids, mut del_files)) = self.confirm_delete.take() else { return };
        let lang = self.lang;
        let mut open = true;
        let mut ok = false;
        let mut cancel = false;
        let any_complete = ids.iter().filter_map(|i| self.eng.find(*i)).any(|j| j.status() == Status::Complete);
        egui::Window::new(tr(lang, "Konfirmasi hapus", "Confirm delete"))
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(format!("{} {} {}", tr(lang, "Hapus", "Delete"), ids.len(), tr(lang, "unduhan dari daftar?", "download(s) from the list?")));
                if any_complete {
                    ui.checkbox(&mut del_files, tr(lang, "Hapus juga berkas yang sudah selesai dari disk", "Also delete completed files from disk"));
                }
                ui.label(RichText::new(tr(lang, "Data unduhan yang belum selesai akan ikut dibersihkan.", "Unfinished partial data will be cleaned up.")).small().weak());
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.add(egui::Button::new(RichText::new(tr(lang, "  Hapus  ", "  Delete  ")).color(Color32::WHITE)).fill(Color32::from_rgb(214, 58, 58))).clicked() {
                        ok = true;
                    }
                    if ui.button(tr(lang, "Batal", "Cancel")).clicked() {
                        cancel = true;
                    }
                });
            });
        if ok {
            for id in &ids {
                self.eng.remove(*id, del_files);
                self.selected.remove(id);
                self.progress.remove(id);
            }
        } else if open && !cancel {
            self.confirm_delete = Some((ids, del_files));
        }
    }

    fn win_options(&mut self, ctx: &egui::Context) {
        let Some((mut s, mut tab)) = self.opts.take() else { return };
        let lang = self.lang;
        let mut open = true;
        let mut ok = false;
        let mut cancel = false;
        egui::Window::new(tr(lang, "Opsi", "Options"))
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, -20.0))
            .open(&mut open)
            .show(ctx, |ui| {
                ui.set_width(540.0);
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut tab, OptTab::General, tr(lang, "Umum", "General"));
                    ui.selectable_value(&mut tab, OptTab::Downloads, tr(lang, "Unduhan", "Downloads"));
                    ui.selectable_value(&mut tab, OptTab::Browser, tr(lang, "Integrasi Browser", "Browser Integration"));
                });
                ui.separator();
                ui.set_min_height(250.0);
                match tab {
                    OptTab::General => {
                        egui::Grid::new("og").num_columns(2).spacing([12.0, 10.0]).show(ui, |ui| {
                            ui.label(tr(lang, "Bahasa", "Language"));
                            ui.horizontal(|ui| {
                                ui.radio_value(&mut s.lang, Lang::Id, "Bahasa Indonesia");
                                ui.radio_value(&mut s.lang, Lang::En, "English");
                            });
                            ui.end_row();
                            ui.label(tr(lang, "Tema", "Theme"));
                            ui.horizontal(|ui| {
                                ui.radio_value(&mut s.theme, Theme::Light, tr(lang, "Terang", "Light"));
                                ui.radio_value(&mut s.theme, Theme::Dark, tr(lang, "Gelap", "Dark"));
                            });
                            ui.end_row();
                        });
                        ui.add_space(6.0);
                        ui.checkbox(&mut s.start_with_windows, tr(lang, "Jalankan otomatis saat Windows menyala", "Start automatically with Windows"));
                        ui.checkbox(&mut s.minimize_on_close, tr(lang, "Tombol X menyembunyikan ke tray (tetap jalan di latar belakang)", "The X button hides to the tray (keeps running in the background)"));
                        ui.checkbox(&mut s.show_complete_dialog, tr(lang, "Tampilkan jendela \"Unduhan selesai\"", "Show the \"Download complete\" window"));
                    }
                    OptTab::Downloads => {
                        egui::Grid::new("od").num_columns(2).spacing([12.0, 10.0]).show(ui, |ui| {
                            ui.label(tr(lang, "Folder unduhan", "Download folder"));
                            ui.horizontal(|ui| {
                                ui.add(egui::TextEdit::singleline(&mut s.download_dir).desired_width(320.0));
                                if ui.button("…").clicked() {
                                    if let Some(p) = platform::pick_folder(&s.download_dir) {
                                        s.download_dir = p;
                                    }
                                }
                            });
                            ui.end_row();
                            ui.label("");
                            ui.checkbox(&mut s.per_category_folder, tr(lang, "Buat sub-folder per kategori (Video, Musik, …)", "Use a sub-folder per category (Video, Music, …)"));
                            ui.end_row();
                            ui.label(tr(lang, "Koneksi per unduhan", "Connections per download"));
                            ui.add(egui::Slider::new(&mut s.connections, 1..=32));
                            ui.end_row();
                            ui.label(tr(lang, "Unduhan bersamaan (antrean)", "Simultaneous downloads (queue)"));
                            ui.add(egui::Slider::new(&mut s.max_simultaneous, 1..=10));
                            ui.end_row();
                            ui.label(tr(lang, "Batas kecepatan", "Speed limit"));
                            ui.horizontal(|ui| {
                                let mut on = s.speed_limit_kb > 0;
                                if ui.checkbox(&mut on, "").changed() {
                                    s.speed_limit_kb = if on { 1024 } else { 0 };
                                }
                                ui.add_enabled(on, egui::DragValue::new(&mut s.speed_limit_kb).range(0..=1_000_000).suffix(" KB/s").speed(16.0));
                            });
                            ui.end_row();
                        });
                        ui.add_space(4.0);
                        ui.label(RichText::new(tr(lang, "Koneksi lebih banyak biasanya lebih cepat, tapi beberapa server membatasi jumlah koneksi.", "More connections are usually faster, but some servers limit connections.")).small().weak());
                    }
                    OptTab::Browser => {
                        ui.label(tr(lang, "Jenis berkas yang otomatis ditangkap dari browser:", "File types automatically captured from the browser:"));
                        ui.add(egui::TextEdit::multiline(&mut s.capture_exts).desired_rows(4).desired_width(f32::INFINITY));
                        if ui.small_button(tr(lang, "Kembalikan ke bawaan", "Restore defaults")).clicked() {
                            s.capture_exts = crate::settings::DEFAULT_EXTS.to_string();
                        }
                        ui.add_space(6.0);
                        ui.checkbox(&mut s.browser_skip_dialog, tr(lang, "Langsung unduh tanpa jendela \"Info Berkas\"", "Start immediately without the \"File Info\" window"));
                        ui.add_space(6.0);
                        if ui.button(tr(lang, "Cara memasang ekstensi browser…", "How to install the browser extension…")).clicked() {
                            self.ext_help = true;
                        }
                    }
                }
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.add(egui::Button::new(RichText::new("   OK   ").strong().color(Color32::WHITE)).fill(ACCENT)).clicked() {
                        ok = true;
                    }
                    if ui.button(tr(lang, "Batal", "Cancel")).clicked() {
                        cancel = true;
                    }
                });
            });
        if ok {
            let autostart_changed = {
                let cur = self.eng.settings.lock().unwrap();
                cur.start_with_windows != s.start_with_windows
            };
            if autostart_changed {
                platform::set_autostart(s.start_with_windows);
            }
            s.connections = s.connections.clamp(1, 32);
            s.save();
            *self.eng.settings.lock().unwrap() = s;
            self.eng.apply_settings();
        } else if open && !cancel {
            self.opts = Some((s, tab));
        }
    }

    fn win_scheduler(&mut self, ctx: &egui::Context) {
        let Some(mut sc) = self.sched.take() else { return };
        let lang = self.lang;
        let mut open = true;
        let mut ok = false;
        let mut cancel = false;
        egui::Window::new(tr(lang, "Penjadwal", "Scheduler"))
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, -20.0))
            .open(&mut open)
            .show(ctx, |ui| {
                ui.set_width(420.0);
                ui.checkbox(&mut sc.enabled, RichText::new(tr(lang, "Aktifkan jadwal untuk memulai antrean", "Enable schedule to start the queue")).strong());
                ui.add_enabled_ui(sc.enabled, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(tr(lang, "Mulai pukul", "Start at"));
                        ui.add(egui::DragValue::new(&mut sc.hour).range(0..=23).custom_formatter(|v, _| format!("{:02}", v as u32)));
                        ui.label(":");
                        ui.add(egui::DragValue::new(&mut sc.minute).range(0..=59).custom_formatter(|v, _| format!("{:02}", v as u32)));
                    });
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut sc.daily, true, tr(lang, "Setiap hari", "Every day"));
                        ui.radio_value(&mut sc.daily, false, tr(lang, "Sekali saja", "Once"));
                    });
                    ui.checkbox(&mut sc.shutdown_after, tr(lang, "Matikan PC setelah antrean selesai", "Shut down the PC when the queue is done"));
                });
                ui.add_space(4.0);
                ui.label(RichText::new(tr(lang, "Semua unduhan yang dihentikan / gagal akan dimasukkan ke antrean pada jam tersebut. Aplikasi harus tetap berjalan.", "All stopped / failed downloads are queued at that time. The app must stay running.")).small().weak());
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.add(egui::Button::new(RichText::new(tr(lang, "  Simpan  ", "  Save  ")).strong().color(Color32::WHITE)).fill(ACCENT)).clicked() {
                        ok = true;
                    }
                    if ui.button(tr(lang, "Mulai antrean sekarang", "Start queue now")).clicked() {
                        self.eng.start_queue();
                    }
                    if ui.button(tr(lang, "Batal", "Cancel")).clicked() {
                        cancel = true;
                    }
                });
            });
        if ok {
            sc.last_fired.clear();
            let mut s = self.eng.settings.lock().unwrap();
            // don't fire immediately if the chosen time already passed today
            let now = chrono::Local::now();
            use chrono::Timelike;
            if (now.hour(), now.minute()) > (sc.hour, sc.minute) {
                sc.last_fired = now.format("%Y-%m-%d").to_string();
            }
            s.schedule = sc;
            s.save();
        } else if open && !cancel {
            self.sched = Some(sc);
        }
    }

    fn win_about(&mut self, ctx: &egui::Context) {
        if !self.about {
            return;
        }
        let lang = self.lang;
        let mut open = true;
        egui::Window::new(tr(lang, "Tentang", "About"))
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, -20.0))
            .open(&mut open)
            .show(ctx, |ui| {
                ui.set_width(380.0);
                ui.vertical_centered(|ui| {
                    if let Some(l) = &self.logo {
                        ui.add(egui::Image::new(l).fit_to_exact_size(vec2(96.0, 96.0)));
                    }
                    ui.add_space(4.0);
                    ui.label(RichText::new("Speed Download Manager").size(20.0).strong());
                    ui.label(RichText::new(format!("{} {}", tr(lang, "Versi", "Version"), env!("CARGO_PKG_VERSION"))).weak());
                    ui.label(RichText::new(tr(lang, "Gratis untuk semua", "Free for everyone")).color(Color32::from_rgb(46, 160, 67)).strong());
                    ui.add_space(10.0);
                    ui.label(tr(lang, "Dikembangkan oleh", "Developed by"));
                    ui.label(RichText::new("Muhammad Khairil").size(16.0).strong());
                    ui.add_space(4.0);
                    if ui.link("Instagram: @karfeedd").clicked() {
                        platform::open_url(INSTAGRAM);
                    }
                    ui.add_space(8.0);
                    if ui.add(egui::Button::new(RichText::new(tr(lang, "  ☕ Dukung lewat Saweria  ", "  ☕ Support on Saweria  ")).color(Color32::WHITE).strong()).fill(ORANGE)).clicked() {
                        platform::open_url(SAWERIA);
                    }
                    ui.add_space(4.0);
                });
            });
        self.about = open;
    }

    fn win_ext_help(&mut self, ctx: &egui::Context) {
        if !self.ext_help {
            return;
        }
        let lang = self.lang;
        let mut open = true;
        egui::Window::new(tr(lang, "Pasang ekstensi browser", "Install the browser extension"))
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, -20.0))
            .open(&mut open)
            .show(ctx, |ui| {
                ui.set_width(520.0);
                ui.label(tr(lang, "Ekstensi membuat unduhan dari Chrome / Edge / Brave otomatis masuk ke Speed Download Manager.", "The extension sends downloads from Chrome / Edge / Brave to Speed Download Manager automatically."));
                ui.add_space(6.0);
                let steps: [&str; 5] = match lang {
                    Lang::Id => [
                        "1. Buka chrome://extensions (Edge: edge://extensions).",
                        "2. Nyalakan \"Mode pengembang\" (Developer mode).",
                        "3. Klik \"Muat yang belum dibuka\" (Load unpacked).",
                        "4. Pilih folder \"Ekstensi Browser\" yang ada di samping SpeedDownloadManager.exe.",
                        "5. Sematkan (pin) ikon Speed Download Manager di toolbar browser.",
                    ],
                    Lang::En => [
                        "1. Open chrome://extensions (Edge: edge://extensions).",
                        "2. Turn on \"Developer mode\".",
                        "3. Click \"Load unpacked\".",
                        "4. Choose the \"Ekstensi Browser\" folder next to SpeedDownloadManager.exe.",
                        "5. Pin the Speed Download Manager icon to the browser toolbar.",
                    ],
                };
                for s in steps {
                    ui.label(s);
                }
                ui.add_space(6.0);
                ui.label(RichText::new(tr(lang, "Tahan tombol Alt saat mengklik tautan untuk melewati penangkapan sekali itu. Klik kanan tautan → \"Unduh dengan Speed Download Manager\" juga bisa.", "Hold Alt while clicking a link to skip capturing once. You can also right-click a link → \"Download with Speed Download Manager\".")).small().weak());
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button(tr(lang, "Buka folder ekstensi", "Open extension folder")).clicked() {
                        if let Ok(exe) = std::env::current_exe() {
                            let dir = exe.parent().map(|p| p.join("Ekstensi Browser")).unwrap_or_default();
                            if dir.exists() {
                                platform::open_path(&dir);
                            } else if let Some(p) = exe.parent() {
                                platform::open_path(p);
                            }
                        }
                    }
                    if ui.button(tr(lang, "Salin chrome://extensions", "Copy chrome://extensions")).clicked() {
                        platform::set_clipboard("chrome://extensions");
                    }
                });
            });
        self.ext_help = open;
    }

    fn handle_keys(&mut self, ctx: &egui::Context) {
        if ctx.wants_keyboard_input() {
            return;
        }
        let (del, sel_all, paste, enter) = ctx.input(|i| {
            (
                i.key_pressed(Key::Delete),
                i.modifiers.command && i.key_pressed(Key::A),
                i.events.iter().any(|e| matches!(e, egui::Event::Paste(_))) || (i.modifiers.command && i.key_pressed(Key::V)),
                i.key_pressed(Key::Enter),
            )
        });
        let no_dialog = self.add_url.is_none() && self.file_dlgs.is_empty() && self.confirm_delete.is_none() && self.opts.is_none();
        if !no_dialog {
            return;
        }
        if del && !self.selected.is_empty() {
            self.ask_delete(self.selected.iter().copied().collect());
        }
        if sel_all {
            self.selected = self.sorted_jobs().iter().map(|j| j.0.id).collect();
        }
        if paste {
            let u = Self::clipboard_url();
            if !u.is_empty() {
                self.open_file_dialog(u, None, None, ReqHeaders::default(), false);
            }
        }
        if enter {
            if let Some(id) = self.selected.iter().next().copied() {
                self.open_job(id);
            }
        }
    }
}

impl App {
    fn hide_to_tray(&mut self, ctx: &egui::Context) {
        self.in_tray = true;
        if cfg!(windows) && self.hwnd != 0 {
            platform::set_main_hidden(self.hwnd, true);
        } else {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }
    }

    fn show_from_tray(&mut self, ctx: &egui::Context) {
        self.in_tray = false;
        if cfg!(windows) && self.hwnd != 0 {
            platform::set_main_hidden(self.hwnd, false);
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.lang = self.eng.settings.lock().unwrap().lang;
        self.apply_theme(ctx);

        if self.first_frame {
            self.first_frame = false;
            #[cfg(windows)]
            {
                use raw_window_handle::{HasWindowHandle, RawWindowHandle};
                if let Ok(h) = frame.window_handle() {
                    if let RawWindowHandle::Win32(w) = h.as_raw() {
                        self.hwnd = w.hwnd.get();
                    }
                }
                self.tray = crate::tray::Tray::new(ctx.clone(), self.tray_tx.clone(), self.lang);
            }
            let _ = &frame;
            if self.start_minimized {
                self.hide_to_tray(ctx);
            }
        }

        // tray icon commands
        while let Ok(cmd) = self.tray_rx.try_recv() {
            use crate::tray::TrayCmd;
            match cmd {
                TrayCmd::Open => self.show_from_tray(ctx),
                TrayCmd::AddUrl => {
                    self.show_from_tray(ctx);
                    self.add_url = Some(Self::clipboard_url());
                }
                TrayCmd::StartQueue => self.eng.start_queue(),
                TrayCmd::StopAll => self.eng.stop_all(),
                TrayCmd::Exit => {
                    self.quitting = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }

        // events from the browser bridge (IDM style: only the pop-up appears)
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                UiEvent::Add(a) => self.open_file_dialog(a.url, a.file_name, a.size, a.headers, true),
                UiEvent::Show => self.show_from_tray(ctx),
            }
        }
        // finished downloads
        let done: Vec<u64> = std::mem::take(&mut *self.eng.completed_events.lock().unwrap());
        if !done.is_empty() {
            let show = self.eng.settings.lock().unwrap().show_complete_dialog;
            for id in done {
                self.progress.remove(&id);
                if self.open_when_done.remove(&id) {
                    if let Some(j) = self.eng.find(id) {
                        platform::open_path(&j.final_path());
                    }
                } else if show && !self.complete.contains(&id) {
                    self.complete.push(id);
                }
            }
        }

        // X button -> hide to the tray, keep running in the background
        if ctx.input(|i| i.viewport().close_requested()) {
            let to_tray = self.eng.settings.lock().unwrap().minimize_on_close;
            if to_tray && !self.quitting {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.hide_to_tray(ctx);
            } else {
                self.eng.stop_all();
                std::thread::sleep(Duration::from_millis(300));
                self.eng.save();
            }
        }

        // tray tooltip: active downloads + speed
        #[cfg(windows)]
        if self.last_tooltip.elapsed() > Duration::from_secs(1) {
            self.last_tooltip = std::time::Instant::now();
            if let Some(t) = &self.tray {
                let jobs = self.eng.all();
                let active = jobs.iter().filter(|j| j.running.load(SeqCst)).count();
                let sp: f64 = jobs.iter().map(|j| j.speed()).sum();
                let tip = if active > 0 {
                    format!("Speed Download Manager\n{} {} • {}", active, self.t("unduhan aktif", "active"), fmt_speed(sp))
                } else {
                    "Speed Download Manager".to_string()
                };
                t.set_tooltip(&tip);
            }
        }

        self.ui_menu(ctx);
        self.ui_toolbar(ctx);
        self.ui_status(ctx);
        self.ui_categories(ctx);
        self.ui_table(ctx);

        self.win_add_url(ctx);
        self.win_file_info(ctx);
        self.win_progress(ctx);
        self.win_complete(ctx);
        self.win_delete(ctx);
        self.win_options(ctx);
        self.win_scheduler(ctx);
        self.win_about(ctx);
        self.win_ext_help(ctx);
        self.handle_keys(ctx);

        let busy = self.eng.all().iter().any(|j| j.running.load(SeqCst)) || !self.progress.is_empty();
        ctx.request_repaint_after(Duration::from_millis(if busy { 250 } else { 1000 }));
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.eng.stop_all();
        std::thread::sleep(Duration::from_millis(300));
        self.eng.save();
    }
}
