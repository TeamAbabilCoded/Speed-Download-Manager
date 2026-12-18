// Speed Download Manager - download engine
// Multi-connection segmented downloads with dynamic segment splitting,
// resume, retries, global speed limit, queue and scheduler.

use crate::settings::{data_dir, Category, Settings};
use serde::{Deserialize, Serialize};
use std::fs::{File, OpenOptions};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const UNKNOWN_END: u64 = u64::MAX;
const MIN_SPLIT: u64 = 1024 * 1024; // don't split pieces smaller than 1 MB
const BUF: usize = 64 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum Status {
    Queued,
    Connecting,
    Downloading,
    Stopped,
    Complete,
    Error,
}

#[derive(Clone, Serialize, Deserialize, Default, Debug)]
pub struct ReqHeaders {
    pub referer: Option<String>,
    pub cookie: Option<String>,
    pub user_agent: Option<String>,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct JobMeta {
    pub url: String,
    pub final_url: String,
    pub file_name: String,
    pub save_dir: String,
    pub category: Category,
    pub size: Option<u64>,
    pub resumable: bool,
    pub status: Status,
    pub error: String,
    pub added: i64,
    pub completed: Option<i64>,
    pub headers: ReqHeaders,
    pub connections: u32,
}

// Connection (segment) states for the progress window
pub const SEG_IDLE: u8 = 0;
pub const SEG_CONNECTING: u8 = 1;
pub const SEG_RECEIVING: u8 = 2;
pub const SEG_DONE: u8 = 3;
pub const SEG_RETRY: u8 = 4;

pub struct Segment {
    pub start: u64,
    pub end: AtomicU64,
    pub done: AtomicU64,
    pub active: AtomicBool,
    pub state: AtomicU8,
}

impl Segment {
    fn new(start: u64, end: u64, done: u64) -> Self {
        Self {
            start,
            end: AtomicU64::new(end),
            done: AtomicU64::new(done),
            active: AtomicBool::new(false),
            state: AtomicU8::new(SEG_IDLE),
        }
    }
    pub fn len(&self) -> u64 {
        let e = self.end.load(SeqCst);
        if e == UNKNOWN_END {
            u64::MAX
        } else {
            e.saturating_sub(self.start)
        }
    }
    pub fn done_clamped(&self) -> u64 {
        self.done.load(SeqCst).min(self.len())
    }
    pub fn remaining(&self) -> u64 {
        self.len().saturating_sub(self.done.load(SeqCst))
    }
}

#[derive(Serialize, Deserialize)]
struct SegSave {
    start: u64,
    end: u64,
    done: u64,
}

#[derive(Serialize, Deserialize)]
struct JobSave {
    id: u64,
    meta: JobMeta,
    segs: Vec<SegSave>,
}

pub struct Job {
    pub id: u64,
    pub meta: Mutex<JobMeta>,
    pub segments: Mutex<Vec<Arc<Segment>>>,
    pub stop: AtomicBool,
    pub running: AtomicBool,
    speed: Mutex<SpeedMeter>,
}

struct SpeedMeter {
    last_time: Instant,
    last_bytes: u64,
    speed: f64,
}

impl Job {
    pub fn downloaded(&self) -> u64 {
        self.segments.lock().unwrap().iter().map(|s| s.done_clamped()).sum()
    }
    pub fn meta(&self) -> JobMeta {
        self.meta.lock().unwrap().clone()
    }
    pub fn status(&self) -> Status {
        self.meta.lock().unwrap().status
    }
    fn set_status(&self, s: Status) {
        self.meta.lock().unwrap().status = s;
    }
    /// bytes/second, smoothed. Call often (GUI does each frame).
    pub fn speed(&self) -> f64 {
        let now = Instant::now();
        let bytes = self.downloaded();
        let mut m = self.speed.lock().unwrap();
        let dt = now.duration_since(m.last_time).as_secs_f64();
        if dt >= 1.0 {
            let inst = bytes.saturating_sub(m.last_bytes) as f64 / dt;
            m.speed = if m.speed == 0.0 { inst } else { m.speed * 0.4 + inst * 0.6 };
            m.last_time = now;
            m.last_bytes = bytes;
        }
        if !self.running.load(SeqCst) {
            m.speed = 0.0;
        }
        m.speed
    }
    pub fn part_path(&self) -> PathBuf {
        let m = self.meta.lock().unwrap();
        Path::new(&m.save_dir).join(format!("{}.sdmpart", m.file_name))
    }
    pub fn final_path(&self) -> PathBuf {
        let m = self.meta.lock().unwrap();
        Path::new(&m.save_dir).join(&m.file_name)
    }
}

pub struct Limiter {
    pub rate: AtomicU64, // bytes per second, 0 = unlimited
    state: Mutex<(f64, Instant)>,
}

impl Limiter {
    fn new() -> Self {
        Self { rate: AtomicU64::new(0), state: Mutex::new((0.0, Instant::now())) }
    }
    fn take(&self, n: usize, stop: &AtomicBool) {
        loop {
            let rate = self.rate.load(SeqCst);
            if rate == 0 || stop.load(SeqCst) {
                return;
            }
            let burst = (rate as f64).max(n as f64);
            let mut st = self.state.lock().unwrap();
            let now = Instant::now();
            st.0 = (st.0 + now.duration_since(st.1).as_secs_f64() * rate as f64).min(burst);
            st.1 = now;
            if st.0 >= n as f64 {
                st.0 -= n as f64;
                return;
            }
            let wait = ((n as f64 - st.0) / rate as f64).clamp(0.005, 0.25);
            drop(st);
            std::thread::sleep(Duration::from_secs_f64(wait));
        }
    }
}

pub struct Engine {
    pub jobs: Mutex<Vec<Arc<Job>>>,
    pub settings: Mutex<Settings>,
    pub limiter: Limiter,
    next_id: AtomicU64,
    pub dirty: AtomicBool,
    pub shutdown_when_done: AtomicBool,
    shutdown_seen_activity: AtomicBool,
    pub completed_events: Mutex<Vec<u64>>,
    agent: ureq::Agent,
}

pub struct ProbeResult {
    pub final_url: String,
    pub size: Option<u64>,
    pub resumable: bool,
    pub file_name: Option<String>,
    pub content_type: String,
}

pub const DEFAULT_UA: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36 SpeedDM/1.0";

fn err_text(e: ureq::Error) -> String {
    match e {
        ureq::Error::Status(code, _) => format!("HTTP {}", code),
        ureq::Error::Transport(t) => {
            let s = t.to_string();
            if s.len() > 160 {
                s[..160].to_string()
            } else {
                s
            }
        }
    }
}

fn request(
    agent: &ureq::Agent,
    url: &str,
    h: &ReqHeaders,
    range: Option<(u64, Option<u64>)>,
) -> Result<ureq::Response, String> {
    let mut r = agent.get(url);
    r = r.set("User-Agent", h.user_agent.as_deref().unwrap_or(DEFAULT_UA));
    r = r.set("Accept", "*/*");
    r = r.set("Accept-Encoding", "identity");
    if let Some(rf) = &h.referer {
        if !rf.is_empty() {
            r = r.set("Referer", rf);
        }
    }
    if let Some(c) = &h.cookie {
        if !c.is_empty() {
            r = r.set("Cookie", c);
        }
    }
    if let Some((a, b)) = range {
        let v = match b {
            Some(b) => format!("bytes={}-{}", a, b),
            None => format!("bytes={}-", a),
        };
        r = r.set("Range", &v);
    }
    r.call().map_err(err_text)
}

pub fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let hex = |c: u8| (c as char).to_digit(16);
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

pub fn sanitize_name(name: &str) -> String {
    let mut s: String = name
        .chars()
        .map(|c| if "<>:\"/\\|?*".contains(c) || c.is_control() { '_' } else { c })
        .collect();
    s = s.trim().trim_end_matches(['.', ' ']).to_string();
    if s.chars().count() > 180 {
        let (stem, ext) = match s.rfind('.') {
            Some(i) if s.len() - i <= 10 => (s[..i].to_string(), s[i..].to_string()),
            _ => (s.clone(), String::new()),
        };
        s = stem.chars().take(170).collect::<String>() + &ext;
    }
    if s.is_empty() {
        "download".to_string()
    } else {
        s
    }
}

pub fn name_from_url(url: &str) -> String {
    let no_q = url.split(['?', '#']).next().unwrap_or(url);
    let last = no_q.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    let n = percent_decode(last);
    if n.is_empty() || n.contains(':') && !n.contains('.') {
        "download".into()
    } else {
        sanitize_name(&n)
    }
}

fn name_from_disposition(cd: &str) -> Option<String> {
    // filename*=UTF-8''name  has priority
    for part in cd.split(';') {
        let p = part.trim();
        let lower = p.to_lowercase();
        if lower.starts_with("filename*=") {
            let v = &p[10..];
            let v = v.trim_matches('"');
            let v = match v.find("''") {
                Some(i) => &v[i + 2..],
                None => v,
            };
            let n = percent_decode(v);
            if !n.is_empty() {
                return Some(sanitize_name(&n));
            }
        }
    }
    for part in cd.split(';') {
        let p = part.trim();
        if p.to_lowercase().starts_with("filename=") {
            let v = p[9..].trim().trim_matches('"');
            if !v.is_empty() {
                return Some(sanitize_name(&percent_decode(v)));
            }
        }
    }
    None
}

fn ext_for_mime(ct: &str) -> Option<&'static str> {
    let ct = ct.split(';').next().unwrap_or("").trim().to_lowercase();
    Some(match ct.as_str() {
        "video/mp4" => "mp4",
        "video/webm" => "webm",
        "video/x-matroska" => "mkv",
        "audio/mpeg" => "mp3",
        "audio/mp4" => "m4a",
        "audio/ogg" => "ogg",
        "application/pdf" => "pdf",
        "application/zip" => "zip",
        "application/x-rar-compressed" | "application/vnd.rar" => "rar",
        "application/x-7z-compressed" => "7z",
        "application/vnd.android.package-archive" => "apk",
        "application/x-msdownload" => "exe",
        "image/jpeg" => "jpg",
        "image/png" => "png",
        _ => return None,
    })
}

pub fn probe(agent: &ureq::Agent, url: &str, h: &ReqHeaders) -> Result<ProbeResult, String> {
    let resp = request(agent, url, h, Some((0, Some(0))))?;
    let status = resp.status();
    let final_url = resp.get_url().to_string();
    let ct = resp.header("content-type").unwrap_or("").to_string();
    let mut file_name = resp.header("content-disposition").and_then(name_from_disposition);
    if file_name.is_none() {
        let n = name_from_url(&final_url);
        let n = if n == "download" { name_from_url(url) } else { n };
        file_name = Some(n);
    }
    // add extension from mime when the name has none
    if let Some(n) = &file_name {
        if !n.contains('.') {
            if let Some(e) = ext_for_mime(&ct) {
                file_name = Some(format!("{}.{}", n, e));
            }
        }
    }
    let (size, resumable) = if status == 206 {
        let total = resp
            .header("content-range")
            .and_then(|cr| cr.rsplit('/').next().map(|s| s.trim().to_string()))
            .and_then(|s| s.parse::<u64>().ok());
        (total, total.is_some())
    } else {
        (resp.header("content-length").and_then(|s| s.trim().parse::<u64>().ok()), false)
    };
    drop(resp);
    Ok(ProbeResult { final_url, size, resumable, file_name, content_type: ct })
}

fn write_at(f: &File, mut buf: &[u8], mut pos: u64) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileExt;
        while !buf.is_empty() {
            let n = f.seek_write(buf, pos)?;
            if n == 0 {
                return Err(std::io::Error::new(std::io::ErrorKind::WriteZero, "write zero"));
            }
            buf = &buf[n..];
            pos += n as u64;
        }
        Ok(())
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileExt;
        let _ = &mut buf;
        let _ = &mut pos;
        f.write_all_at(buf, pos)
    }
}

pub fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let p = dir.join(name);
    if !p.exists() {
        return p;
    }
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    for i in 1..10000 {
        let p = dir.join(format!("{} ({}){}", stem, i, ext));
        if !p.exists() {
            return p;
        }
    }
    p
}

fn now_ts() -> i64 {
    chrono::Local::now().timestamp()
}

impl Engine {
    pub fn new(settings: Settings) -> Arc<Self> {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(20))
            .timeout_read(Duration::from_secs(40))
            .redirects(10)
            .build();
        let e = Arc::new(Self {
            jobs: Mutex::new(Vec::new()),
            limiter: Limiter::new(),
            settings: Mutex::new(settings),
            next_id: AtomicU64::new(1),
            dirty: AtomicBool::new(false),
            shutdown_when_done: AtomicBool::new(false),
            shutdown_seen_activity: AtomicBool::new(false),
            completed_events: Mutex::new(Vec::new()),
            agent,
        });
        e.apply_settings();
        e.load();
        e
    }

    pub fn agent(&self) -> ureq::Agent {
        self.agent.clone()
    }

    pub fn apply_settings(&self) {
        let kb = self.settings.lock().unwrap().speed_limit_kb;
        self.limiter.rate.store(kb * 1024, SeqCst);
    }

    pub fn find(&self, id: u64) -> Option<Arc<Job>> {
        self.jobs.lock().unwrap().iter().find(|j| j.id == id).cloned()
    }

    pub fn all(&self) -> Vec<Arc<Job>> {
        self.jobs.lock().unwrap().clone()
    }

    /// Adds a job. `start_now` starts it immediately, otherwise it is left stopped.
    pub fn add(
        self: &Arc<Self>,
        url: String,
        file_name: String,
        save_dir: String,
        size: Option<u64>,
        headers: ReqHeaders,
        start_now: bool,
    ) -> u64 {
        let id = self.next_id.fetch_add(1, SeqCst);
        let connections = self.settings.lock().unwrap().connections.clamp(1, 32);
        let meta = JobMeta {
            category: Category::from_name(&file_name),
            final_url: url.clone(),
            url,
            file_name: sanitize_name(&file_name),
            save_dir,
            size,
            resumable: false,
            status: Status::Stopped,
            error: String::new(),
            added: now_ts(),
            completed: None,
            headers,
            connections,
        };
        let job = Arc::new(Job {
            id,
            meta: Mutex::new(meta),
            segments: Mutex::new(Vec::new()),
            stop: AtomicBool::new(false),
            running: AtomicBool::new(false),
            speed: Mutex::new(SpeedMeter { last_time: Instant::now(), last_bytes: 0, speed: 0.0 }),
        });
        self.jobs.lock().unwrap().push(job);
        self.dirty.store(true, SeqCst);
        if start_now {
            self.start(id);
        }
        self.save();
        id
    }

    pub fn start(self: &Arc<Self>, id: u64) {
        let Some(job) = self.find(id) else { return };
        if job.status() == Status::Complete {
            return;
        }
        if job.running.swap(true, SeqCst) {
            return;
        }
        job.stop.store(false, SeqCst);
        {
            let mut m = job.meta.lock().unwrap();
            m.status = Status::Connecting;
            m.error.clear();
        }
        let eng = self.clone();
        std::thread::spawn(move || {
            eng.run_job(job);
        });
    }

    pub fn enqueue(&self, id: u64) {
        if let Some(j) = self.find(id) {
            let st = j.status();
            if !j.running.load(SeqCst) && st != Status::Complete {
                j.set_status(Status::Queued);
                self.dirty.store(true, SeqCst);
            }
        }
    }

    pub fn stop(&self, id: u64) {
        if let Some(j) = self.find(id) {
            j.stop.store(true, SeqCst);
            if !j.running.load(SeqCst) && j.status() != Status::Complete {
                j.set_status(Status::Stopped);
            }
            self.dirty.store(true, SeqCst);
        }
    }

    pub fn stop_all(&self) {
        for j in self.all() {
            self.stop(j.id);
        }
    }

    pub fn remove(&self, id: u64, delete_file: bool) {
        let Some(job) = self.find(id) else { return };
        job.stop.store(true, SeqCst);
        self.jobs.lock().unwrap().retain(|j| j.id != id);
        self.dirty.store(true, SeqCst);
        let complete = job.status() == Status::Complete;
        std::thread::spawn(move || {
            for _ in 0..100 {
                if !job.running.load(SeqCst) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            if complete {
                if delete_file {
                    let _ = std::fs::remove_file(job.final_path());
                }
            } else {
                // unfinished data is useless without the job, always clean it
                let _ = std::fs::remove_file(job.part_path());
            }
        });
        self.save();
    }

    /// Restart a download from zero (used for "Redownload").
    pub fn reset(&self, id: u64) {
        if let Some(j) = self.find(id) {
            if j.running.load(SeqCst) {
                return;
            }
            j.segments.lock().unwrap().clear();
            let _ = std::fs::remove_file(j.part_path());
            let mut m = j.meta.lock().unwrap();
            m.status = Status::Stopped;
            m.completed = None;
            m.error.clear();
            self.dirty.store(true, SeqCst);
        }
    }

    fn run_job(self: &Arc<Self>, job: Arc<Job>) {
        let result = self.run_job_inner(&job);
        {
            let mut m = job.meta.lock().unwrap();
            match result {
                Ok(true) => {
                    m.status = Status::Complete;
                    m.completed = Some(now_ts());
                    m.error.clear();
                }
                Ok(false) => m.status = Status::Stopped,
                Err(e) => {
                    m.status = Status::Error;
                    m.error = e;
                }
            }
        }
        for s in job.segments.lock().unwrap().iter() {
            s.active.store(false, SeqCst);
            if s.state.load(SeqCst) != SEG_DONE {
                s.state.store(SEG_IDLE, SeqCst);
            }
        }
        job.running.store(false, SeqCst);
        if job.status() == Status::Complete {
            self.completed_events.lock().unwrap().push(job.id);
        }
        self.dirty.store(true, SeqCst);
        self.save();
    }

    /// Ok(true) = complete, Ok(false) = stopped by user
    fn run_job_inner(self: &Arc<Self>, job: &Arc<Job>) -> Result<bool, String> {
        let meta = job.meta();
        let need_probe = job.segments.lock().unwrap().is_empty();
        let mut resumable = meta.resumable;
        if need_probe {
            let p = probe(&self.agent, &meta.url, &meta.headers)?;
            resumable = p.resumable;
            let n = if p.resumable && p.size.unwrap_or(0) >= 2 * MIN_SPLIT {
                meta.connections.clamp(1, 32) as u64
            } else {
                1
            };
            let mut segs = Vec::new();
            match (p.size, p.resumable) {
                (Some(size), true) => {
                    let piece = size / n;
                    for i in 0..n {
                        let s = i * piece;
                        let e = if i == n - 1 { size } else { (i + 1) * piece };
                        segs.push(Arc::new(Segment::new(s, e, 0)));
                    }
                }
                (Some(size), false) => segs.push(Arc::new(Segment::new(0, size, 0))),
                (None, _) => segs.push(Arc::new(Segment::new(0, UNKNOWN_END, 0))),
            }
            *job.segments.lock().unwrap() = segs;
            let mut m = job.meta.lock().unwrap();
            m.final_url = p.final_url;
            m.size = p.size;
            m.resumable = p.resumable;
        } else if !resumable {
            // server can't resume: start again from zero
            let segs = job.segments.lock().unwrap();
            for s in segs.iter() {
                s.done.store(0, SeqCst);
            }
        }
        if job.stop.load(SeqCst) {
            return Ok(false);
        }

        let meta = job.meta();
        std::fs::create_dir_all(&meta.save_dir).map_err(|e| format!("Folder: {}", e))?;
        let part = job.part_path();
        {
            let f = OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(false)
                .open(&part)
                .map_err(|e| format!("File: {}", e))?;
            if !resumable {
                f.set_len(0).ok();
            }
            if let (Some(size), true) = (meta.size, resumable) {
                if f.metadata().map(|m| m.len()).unwrap_or(0) != size {
                    f.set_len(size).map_err(|e| format!("Disk: {}", e))?;
                }
            }
        }
        job.set_status(Status::Downloading);

        let workers = if resumable { meta.connections.clamp(1, 32) as usize } else { 1 };
        let errors: Mutex<Vec<String>> = Mutex::new(Vec::new());
        std::thread::scope(|s| {
            for _ in 0..workers {
                s.spawn(|| {
                    if let Err(e) = self.worker(job, &part, resumable) {
                        errors.lock().unwrap().push(e);
                    }
                });
                std::thread::sleep(Duration::from_millis(60));
            }
        });

        if job.stop.load(SeqCst) {
            return Ok(false);
        }
        // finished?
        let segs: Vec<Arc<Segment>> = job.segments.lock().unwrap().clone();
        let all_done = segs.iter().all(|s| s.remaining() == 0);
        if !all_done {
            let e = errors.lock().unwrap().first().cloned().unwrap_or_else(|| "Unknown error".into());
            return Err(e);
        }
        let total: u64 = segs.iter().map(|s| s.done_clamped()).sum();
        {
            let mut m = job.meta.lock().unwrap();
            if m.size.is_none() {
                m.size = Some(total);
            }
        }
        // rename .sdmpart -> final name (never overwrite another file)
        let meta = job.meta();
        let dest = unique_path(Path::new(&meta.save_dir), &meta.file_name);
        std::fs::rename(&part, &dest).map_err(|e| format!("Rename: {}", e))?;
        if let Some(n) = dest.file_name() {
            job.meta.lock().unwrap().file_name = n.to_string_lossy().to_string();
        }
        Ok(true)
    }

    fn pick_segment(&self, job: &Job, resumable: bool) -> Option<Arc<Segment>> {
        let mut segs = job.segments.lock().unwrap();
        for s in segs.iter() {
            if !s.active.load(SeqCst) && s.remaining() > 0 {
                s.active.store(true, SeqCst);
                return Some(s.clone());
            }
        }
        if !resumable {
            return None;
        }
        // dynamic segmentation: split the biggest remaining piece in half
        let best = segs
            .iter()
            .filter(|s| s.active.load(SeqCst) && s.end.load(SeqCst) != UNKNOWN_END)
            .max_by_key(|s| s.remaining())?
            .clone();
        let rem = best.remaining();
        if rem < 2 * MIN_SPLIT {
            return None;
        }
        let pos = best.start + best.done.load(SeqCst);
        let mid = pos + rem / 2;
        let old_end = best.end.load(SeqCst);
        best.end.store(mid, SeqCst);
        let ns = Arc::new(Segment::new(mid, old_end, 0));
        ns.active.store(true, SeqCst);
        segs.push(ns.clone());
        Some(ns)
    }

    fn worker(&self, job: &Job, part: &Path, resumable: bool) -> Result<(), String> {
        let file = OpenOptions::new().write(true).open(part).map_err(|e| format!("File: {}", e))?;
        let mut buf = vec![0u8; BUF];
        loop {
            if job.stop.load(SeqCst) {
                return Ok(());
            }
            let Some(seg) = self.pick_segment(job, resumable) else { return Ok(()) };
            let mut retries = 0u32;
            let url = job.meta.lock().unwrap().final_url.clone();
            let headers = job.meta.lock().unwrap().headers.clone();
            let res: Result<(), String> = loop {
                if job.stop.load(SeqCst) {
                    break Ok(());
                }
                let pos = seg.start + seg.done.load(SeqCst);
                let end = seg.end.load(SeqCst);
                if pos >= end {
                    break Ok(());
                }
                seg.state.store(SEG_CONNECTING, SeqCst);
                let range = if resumable {
                    Some((pos, if end == UNKNOWN_END { None } else { Some(end - 1) }))
                } else {
                    None
                };
                let attempt: Result<(), String> = (|| {
                    let resp = request(&self.agent, &url, &headers, range)?;
                    if resumable && resp.status() != 206 {
                        return Err("Server menolak permintaan sebagian (range)".into());
                    }
                    seg.state.store(SEG_RECEIVING, SeqCst);
                    let mut rd = resp.into_reader();
                    loop {
                        if job.stop.load(SeqCst) {
                            return Ok(());
                        }
                        let end = seg.end.load(SeqCst);
                        let pos = seg.start + seg.done.load(SeqCst);
                        if pos >= end {
                            return Ok(());
                        }
                        let want = if end == UNKNOWN_END { BUF } else { ((end - pos) as usize).min(BUF) };
                        let n = rd.read(&mut buf[..want]).map_err(|e| e.to_string())?;
                        if n == 0 {
                            if end == UNKNOWN_END {
                                seg.end.store(pos, SeqCst);
                                return Ok(());
                            }
                            return Err("Koneksi terputus".into());
                        }
                        self.limiter.take(n, &job.stop);
                        write_at(&file, &buf[..n], pos).map_err(|e| format!("Disk: {}", e))?;
                        seg.done.fetch_add(n as u64, SeqCst);
                        retries = 0;
                    }
                })();
                match attempt {
                    Ok(()) => continue,
                    Err(e) => {
                        if !resumable && seg.done.load(SeqCst) > 0 {
                            // can't continue mid-file on this server
                            seg.done.store(0, SeqCst);
                            let _ = file.set_len(0);
                        }
                        retries += 1;
                        if retries > 8 || e.starts_with("HTTP 4") {
                            break Err(e);
                        }
                        seg.state.store(SEG_RETRY, SeqCst);
                        let wait = (1u64 << retries.min(4)).min(15);
                        for _ in 0..wait * 10 {
                            if job.stop.load(SeqCst) {
                                break;
                            }
                            std::thread::sleep(Duration::from_millis(100));
                        }
                    }
                }
            };
            seg.active.store(false, SeqCst);
            match res {
                Ok(()) => {
                    if seg.remaining() == 0 {
                        seg.state.store(SEG_DONE, SeqCst);
                    } else {
                        seg.state.store(SEG_IDLE, SeqCst);
                    }
                }
                Err(e) => {
                    seg.state.store(SEG_IDLE, SeqCst);
                    return Err(e);
                }
            }
        }
    }

    // ---------------- persistence ----------------
    fn jobs_file() -> PathBuf {
        data_dir().join("downloads.json")
    }

    pub fn save(&self) {
        let jobs = self.all();
        let list: Vec<JobSave> = jobs
            .iter()
            .map(|j| JobSave {
                id: j.id,
                meta: j.meta(),
                segs: j
                    .segments
                    .lock()
                    .unwrap()
                    .iter()
                    .map(|s| SegSave { start: s.start, end: s.end.load(SeqCst), done: s.done_clamped() })
                    .collect(),
            })
            .collect();
        if let Ok(s) = serde_json::to_string(&list) {
            let p = Self::jobs_file();
            let tmp = p.with_extension("tmp");
            if std::fs::write(&tmp, s).is_ok() {
                let _ = std::fs::rename(tmp, p);
            }
        }
        self.dirty.store(false, SeqCst);
    }

    fn load(&self) {
        let Ok(s) = std::fs::read_to_string(Self::jobs_file()) else { return };
        let Ok(list) = serde_json::from_str::<Vec<JobSave>>(&s) else { return };
        let mut max_id = 0;
        let mut jobs = self.jobs.lock().unwrap();
        for js in list {
            max_id = max_id.max(js.id);
            let mut meta = js.meta;
            if matches!(meta.status, Status::Downloading | Status::Connecting | Status::Queued) {
                meta.status = Status::Stopped;
            }
            let segs = js
                .segs
                .into_iter()
                .map(|s| {
                    let seg = Segment::new(s.start, s.end, s.done);
                    if seg.remaining() == 0 {
                        seg.state.store(SEG_DONE, SeqCst);
                    }
                    Arc::new(seg)
                })
                .collect();
            jobs.push(Arc::new(Job {
                id: js.id,
                meta: Mutex::new(meta),
                segments: Mutex::new(segs),
                stop: AtomicBool::new(false),
                running: AtomicBool::new(false),
                speed: Mutex::new(SpeedMeter { last_time: Instant::now(), last_bytes: 0, speed: 0.0 }),
            }));
        }
        self.next_id.store(max_id + 1, SeqCst);
    }

    // ---------------- queue + scheduler ----------------
    pub fn spawn_manager(self: &Arc<Self>) {
        let eng = self.clone();
        std::thread::spawn(move || {
            let mut last_save = Instant::now();
            loop {
                std::thread::sleep(Duration::from_millis(500));
                eng.tick_queue();
                eng.tick_schedule();
                eng.tick_shutdown();
                if last_save.elapsed() > Duration::from_secs(3) {
                    let any_running = eng.all().iter().any(|j| j.running.load(SeqCst));
                    if any_running || eng.dirty.load(SeqCst) {
                        eng.save();
                    }
                    last_save = Instant::now();
                }
            }
        });
    }

    fn tick_queue(self: &Arc<Self>) {
        let max = self.settings.lock().unwrap().max_simultaneous.clamp(1, 20) as usize;
        let jobs = self.all();
        let mut running = jobs.iter().filter(|j| j.running.load(SeqCst)).count();
        for j in jobs.iter() {
            if running >= max {
                break;
            }
            if j.status() == Status::Queued && !j.running.load(SeqCst) {
                self.start(j.id);
                running += 1;
            }
        }
    }

    pub fn start_queue(&self) {
        for j in self.all() {
            if matches!(j.status(), Status::Stopped | Status::Error) {
                self.enqueue(j.id);
            }
        }
    }

    pub fn stop_queue(&self) {
        for j in self.all() {
            if j.status() == Status::Queued {
                j.set_status(Status::Stopped);
            }
        }
        self.dirty.store(true, SeqCst);
    }

    fn tick_schedule(&self) {
        let now = chrono::Local::now();
        let today = now.format("%Y-%m-%d").to_string();
        let mut st = self.settings.lock().unwrap();
        let sc = &mut st.schedule;
        if !sc.enabled {
            return;
        }
        use chrono::Timelike;
        let due = now.hour() > sc.hour || (now.hour() == sc.hour && now.minute() >= sc.minute);
        // fire within 30 minutes of the chosen time, once per day
        let within = (now.hour() * 60 + now.minute()) as i64 - (sc.hour * 60 + sc.minute) as i64;
        if due && within <= 30 && sc.last_fired != today {
            sc.last_fired = today;
            if !sc.daily {
                sc.enabled = false;
            }
            let shutdown = sc.shutdown_after;
            let snapshot = st.clone();
            drop(st);
            snapshot.save();
            self.start_queue();
            if shutdown {
                self.shutdown_when_done.store(true, SeqCst);
                self.shutdown_seen_activity.store(false, SeqCst);
            }
        }
    }

    fn tick_shutdown(&self) {
        if !self.shutdown_when_done.load(SeqCst) {
            return;
        }
        let jobs = self.all();
        let busy = jobs
            .iter()
            .any(|j| j.running.load(SeqCst) || j.status() == Status::Queued);
        if busy {
            self.shutdown_seen_activity.store(true, SeqCst);
            return;
        }
        if self.shutdown_seen_activity.load(SeqCst) {
            self.shutdown_when_done.store(false, SeqCst);
            self.save();
            crate::platform::shutdown_pc();
        }
    }
}
