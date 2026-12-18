use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum Lang {
    Id,
    En,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum Theme {
    Light,
    Dark,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct Schedule {
    pub enabled: bool,
    pub hour: u32,
    pub minute: u32,
    pub daily: bool,
    pub shutdown_after: bool,
    pub last_fired: String,
}

impl Default for Schedule {
    fn default() -> Self {
        Self {
            enabled: false,
            hour: 2,
            minute: 0,
            daily: true,
            shutdown_after: false,
            last_fired: String::new(),
        }
    }
}

pub const DEFAULT_EXTS: &str = "3gp 7z aac ace apk aif arj asf avi bin bz2 deb dmg exe flac flv gz gzip img iso jar m4a m4v mkv mov mp3 mp4 mpeg mpg msi msu ogg ogv pdf ppt pptx doc docx xls xlsx r0* r1* rar rpm sea sit sitx tar tgz tif tiff torrent wav webm wma wmv xz z zip zst";

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct Settings {
    pub lang: Lang,
    pub theme: Theme,
    pub download_dir: String,
    pub per_category_folder: bool,
    pub connections: u32,
    pub max_simultaneous: u32,
    pub speed_limit_kb: u64,
    pub show_complete_dialog: bool,
    pub minimize_on_close: bool,
    pub start_with_windows: bool,
    pub capture_exts: String,
    pub browser_skip_dialog: bool,
    pub schedule: Schedule,
}

impl Default for Settings {
    fn default() -> Self {
        let dl = dirs::download_dir()
            .unwrap_or_else(|| dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")).join("Downloads"));
        Self {
            lang: Lang::Id,
            theme: Theme::Light,
            download_dir: dl.to_string_lossy().to_string(),
            per_category_folder: true,
            connections: 8,
            max_simultaneous: 3,
            speed_limit_kb: 0,
            show_complete_dialog: true,
            minimize_on_close: true,
            start_with_windows: false,
            capture_exts: DEFAULT_EXTS.to_string(),
            browser_skip_dialog: false,
            schedule: Schedule::default(),
        }
    }
}

pub fn data_dir() -> PathBuf {
    let d = dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("SpeedDownloadManager");
    let _ = std::fs::create_dir_all(&d);
    d
}

impl Settings {
    pub fn load() -> Self {
        let p = data_dir().join("settings.json");
        std::fs::read_to_string(p)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }
    pub fn save(&self) {
        let p = data_dir().join("settings.json");
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let tmp = p.with_extension("tmp");
            if std::fs::write(&tmp, s).is_ok() {
                let _ = std::fs::rename(tmp, p);
            }
        }
    }
    pub fn ext_list(&self) -> Vec<String> {
        self.capture_exts
            .split(|c: char| c.is_whitespace() || c == ',')
            .filter(|s| !s.is_empty())
            .map(|s| s.trim_start_matches('.').to_lowercase())
            .collect()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug, Hash)]
pub enum Category {
    Compressed,
    Documents,
    Music,
    Video,
    Programs,
    Other,
}

pub const CATEGORIES: [Category; 6] = [
    Category::Compressed,
    Category::Documents,
    Category::Music,
    Category::Video,
    Category::Programs,
    Category::Other,
];

impl Category {
    pub fn from_name(name: &str) -> Self {
        let ext = name.rsplit('.').next().unwrap_or("").to_lowercase();
        if name.rfind('.').is_none() {
            return Category::Other;
        }
        match ext.as_str() {
            "zip" | "rar" | "7z" | "gz" | "tar" | "tgz" | "bz2" | "xz" | "zst" | "iso" | "img" | "arj"
            | "ace" | "cab" | "lz" | "lzma" => Category::Compressed,
            "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "rtf" | "odt" | "ods"
            | "epub" | "csv" | "psd" => Category::Documents,
            "mp3" | "wav" | "flac" | "aac" | "m4a" | "ogg" | "wma" | "opus" | "aif" => Category::Music,
            "mp4" | "mkv" | "avi" | "mov" | "webm" | "flv" | "wmv" | "m4v" | "mpg" | "mpeg" | "3gp"
            | "ogv" | "ts" => Category::Video,
            "exe" | "msi" | "apk" | "dmg" | "deb" | "rpm" | "msu" | "appx" | "msix" | "jar"
            | "bat" => Category::Programs,
            _ => Category::Other,
        }
    }
    pub fn folder(&self) -> &'static str {
        match self {
            Category::Compressed => "Compressed",
            Category::Documents => "Documents",
            Category::Music => "Music",
            Category::Video => "Video",
            Category::Programs => "Programs",
            Category::Other => "General",
        }
    }
    pub fn label(&self, lang: Lang) -> &'static str {
        match (self, lang) {
            (Category::Compressed, Lang::Id) => "Arsip",
            (Category::Compressed, Lang::En) => "Compressed",
            (Category::Documents, Lang::Id) => "Dokumen",
            (Category::Documents, Lang::En) => "Documents",
            (Category::Music, Lang::Id) => "Musik",
            (Category::Music, Lang::En) => "Music",
            (Category::Video, Lang::Id) => "Video",
            (Category::Video, Lang::En) => "Video",
            (Category::Programs, Lang::Id) => "Program",
            (Category::Programs, Lang::En) => "Programs",
            (Category::Other, Lang::Id) => "Lainnya",
            (Category::Other, Lang::En) => "General",
        }
    }
}
