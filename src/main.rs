// Speed Download Manager
// Dikembangkan oleh Muhammad Khairil — Instagram @karfeedd — https://saweria.co/kardebleach
#![cfg_attr(windows, windows_subsystem = "windows")]

mod app;
mod engine;
mod icons;
mod platform;
mod server;
mod settings;
mod tray;

use std::sync::Arc;

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() >= 4 && args[1] == "--test-download" {
        test_download(&args[2], &args[3], args.get(4).and_then(|s| s.parse().ok()).unwrap_or(8));
        return Ok(());
    }
    if server::already_running() {
        return Ok(());
    }
    let minimized = args.iter().any(|a| a == "--minimized");
    let eng = engine::Engine::new(settings::Settings::load());
    eng.spawn_manager();
    let icon = eframe::egui::IconData {
        rgba: include_bytes!("../assets/icon64.rgba").to_vec(),
        width: 64,
        height: 64,
    };
    let opts = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Speed Download Manager")
            .with_app_id("speed-download-manager")
            .with_inner_size([1100.0, 660.0])
            .with_min_inner_size([780.0, 440.0])
            .with_icon(Arc::new(icon)),
        ..Default::default()
    };
    eframe::run_native(
        "Speed Download Manager",
        opts,
        Box::new(move |cc| Ok(Box::new(app::App::new(cc, eng, minimized)))),
    )
}

/// Headless engine test: SpeedDownloadManager --test-download URL DIR [connections]
fn test_download(url: &str, dir: &str, conns: u32) {
    let mut s = settings::Settings::default();
    s.connections = conns;
    s.speed_limit_kb = std::env::var("SDM_TEST_LIMIT").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    let eng = engine::Engine::new(s);
    let agent = eng.agent();
    let p = engine::probe(&agent, url, &Default::default()).expect("probe");
    println!("probe: name={:?} size={:?} resumable={}", p.file_name, p.size, p.resumable);
    let id = eng.add(url.into(), p.file_name.unwrap_or("download".into()), dir.into(), p.size, Default::default(), true);
    let job = eng.find(id).unwrap();
    let t0 = std::time::Instant::now();
    let mut stopped_once = false;
    loop {
        std::thread::sleep(std::time::Duration::from_millis(300));
        let st = job.status();
        let segs = job.segments.lock().unwrap().len();
        println!("{:?} {} / {:?} segs={} speed={:.0}", st, job.downloaded(), job.meta().size, segs, job.speed());
        if std::env::var("SDM_TEST_PAUSE").is_ok() && !stopped_once && job.downloaded() > 0 && t0.elapsed().as_secs_f32() > 1.0 {
            stopped_once = true;
            eng.stop(id);
            while job.running.load(std::sync::atomic::Ordering::SeqCst) { std::thread::sleep(std::time::Duration::from_millis(50)); }
            println!("-- paused at {}, resuming", job.downloaded());
            eng.start(id);
        }
        if matches!(st, engine::Status::Complete | engine::Status::Error) {
            println!("final: {:?} err={} file={} in {:.1}s", st, job.meta().error, job.final_path().display(), t0.elapsed().as_secs_f32());
            break;
        }
    }
}
