// System-tray icon (bottom-right of the taskbar), like IDM.
#[cfg(windows)]
use std::sync::mpsc::Sender;

#[derive(Clone, Copy, Debug)]
pub enum TrayCmd {
    Open,
    AddUrl,
    StartQueue,
    StopAll,
    Exit,
}

#[cfg(windows)]
pub struct Tray {
    icon: tray_icon::TrayIcon,
}

#[cfg(windows)]
impl Tray {
    pub fn new(ctx: eframe::egui::Context, tx: Sender<TrayCmd>, lang: crate::settings::Lang) -> Option<Self> {
        use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
        use tray_icon::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
        let id = lang == crate::settings::Lang::Id;
        let t = |a: &str, b: &str| if id { a.to_string() } else { b.to_string() };
        let open = MenuItem::with_id("open", t("Buka Speed Download Manager", "Open Speed Download Manager"), true, None);
        let add = MenuItem::with_id("add", t("Tambah URL…", "Add URL…"), true, None);
        let q = MenuItem::with_id("queue", t("Mulai antrean", "Start queue"), true, None);
        let stop = MenuItem::with_id("stop", t("Hentikan semua unduhan", "Stop all downloads"), true, None);
        let exit = MenuItem::with_id("exit", t("Keluar", "Exit"), true, None);
        let menu = Menu::new();
        menu.append_items(&[&open, &add, &PredefinedMenuItem::separator(), &q, &stop, &PredefinedMenuItem::separator(), &exit]).ok()?;

        let rgba = include_bytes!("../assets/icon64.rgba").to_vec();
        let icon = tray_icon::Icon::from_rgba(rgba, 64, 64).ok()?;
        let tray = TrayIconBuilder::new()
            .with_icon(icon)
            .with_tooltip("Speed Download Manager")
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()
            .ok()?;

        let (tx1, ctx1) = (tx.clone(), ctx.clone());
        MenuEvent::set_event_handler(Some(move |e: MenuEvent| {
            let cmd = match e.id.0.as_str() {
                "open" => TrayCmd::Open,
                "add" => TrayCmd::AddUrl,
                "queue" => TrayCmd::StartQueue,
                "stop" => TrayCmd::StopAll,
                "exit" => TrayCmd::Exit,
                _ => return,
            };
            let _ = tx1.send(cmd);
            ctx1.request_repaint();
        }));
        TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
            let open = matches!(
                e,
                TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. }
                    | TrayIconEvent::DoubleClick { button: MouseButton::Left, .. }
            );
            if open {
                let _ = tx.send(TrayCmd::Open);
                ctx.request_repaint();
            }
        }));
        Some(Self { icon: tray })
    }

    pub fn set_tooltip(&self, s: &str) {
        let _ = self.icon.set_tooltip(Some(s));
    }
}
