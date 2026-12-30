//! Dosya dönüştürme: JPG, PNG, küçültme (GdkPixbuf), ZIP, WebP/MP3/WAV/GIF/video (ffmpeg), Office→PDF (libreoffice).
//! Asıl dosyaya dokunmaz; yeni dosyayı yanına kaydeder.
use crate::image;
use crate::sys;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

const IMAGES: &[&str] = &["jpg", "jpeg", "jfif", "png", "webp", "bmp", "tif", "tiff"];
const VIDEOS: &[&str] = &["mp4", "mkv", "mov", "avi", "webm", "m4v", "flv", "mpg", "mpeg"];
const SOUNDS: &[&str] = &["mp3", "wav", "flac", "m4a", "ogg", "opus", "aac"];
const PAPERS: &[&str] = &["doc", "docx", "rtf", "odt", "xls", "xlsx", "ods", "ppt", "pptx", "odp"];

fn end_of(path: &str) -> String {
    Path::new(path).extension().map_or(String::new(), |e| e.to_string_lossy().to_lowercase())
}

fn fits(id: &str, path: &str) -> bool {
    let end = end_of(path);
    let is = |l: &[&str]| l.contains(&end.as_str());
    match id {
        "zip" => true,
        _ if Path::new(path).is_dir() => false,
        "jpg" => is(IMAGES) && !["jpg", "jpeg", "jfif"].contains(&end.as_str()),
        "png" | "webp" => is(IMAGES) && end != id,
        "kucult" => is(IMAGES),
        "video" | "gif" => is(VIDEOS),
        "mp3" | "wav" => (is(VIDEOS) && id == "mp3") || (is(SOUNDS) && end != id),
        "belge" => is(PAPERS),
        _ => false,
    }
}

fn has_cmd(name: &str) -> bool {
    let Some(all) = std::env::var_os("PATH") else { return false };
    std::env::split_paths(&all).any(|d| d.join(name).is_file())
}

pub fn choices(paths: &[String]) -> Vec<(&'static str, &'static str, &'static str, usize)> {
    let has_ff = has_cmd("ffmpeg");
    let has_lo = has_cmd("libreoffice");
    let has_zip = has_cmd("zip");
    [
        ("kucult", "\u{E740}", "Resmi küçült (1600px)", true),
        ("jpg", "\u{EB9F}", "JPG yap", true),
        ("png", "\u{EB9F}", "PNG yap", true),
        ("webp", "\u{EB9F}", "WebP yap", has_ff),
        ("video", "\u{E714}", "Videoyu küçült", has_ff),
        ("gif", "\u{E8B2}", "GIF yap (ilk 15 sn)", has_ff),
        ("mp3", "\u{E8D6}", "MP3 yap", has_ff),
        ("wav", "\u{E8D6}", "WAV yap", has_ff),
        ("belge", "\u{EA90}", "PDF yap", has_lo),
        ("zip", "\u{E7B8}", "Zip'le", has_zip),
    ]
    .into_iter()
    .filter(|c| c.3)
    .map(|(id, glyph, text, _)| (id, glyph, text, paths.iter().filter(|p| fits(id, p)).count()))
    .filter(|c| c.3 > 0)
    .collect()
}

#[derive(Default, Clone)]
pub struct State {
    pub part: f32,
    pub made: Vec<String>,
    pub fails: Vec<String>,
    pub done: bool,
}

static STATE: Mutex<State> = Mutex::new(State { part: 0.0, made: vec![], fails: vec![], done: false });

pub fn state() -> State {
    STATE.lock().unwrap().clone()
}

pub struct Work {
    stop: Arc<AtomicBool>,
}

impl Drop for Work {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

pub fn start(kind: &'static str, paths: Vec<String>, message: u32) -> Work {
    let stop = Arc::new(AtomicBool::new(false));
    let cancel = stop.clone();
    *STATE.lock().unwrap() = State::default();

    let _ = std::thread::Builder::new().stack_size(512 * 1024).spawn(move || {
        let targets: Vec<String> = paths.into_iter().filter(|p| fits(kind, p)).collect();
        let total = targets.len().max(1);
        if kind == "zip" && !targets.is_empty() {
            let first = Path::new(&targets[0]);
            let parent = first.parent().unwrap_or_else(|| Path::new("."));
            let out = unique_path(parent, "arsiv", "zip");
            let mut cmd = Command::new("zip");
            cmd.arg("-j").arg("-q").arg(&out);
            for t in &targets {
                cmd.arg(t);
            }
            let ok = cmd.stdin(Stdio::null()).status().is_ok_and(|s| s.success());
            let mut st = STATE.lock().unwrap();
            if ok {
                st.made.push(out.to_string_lossy().into_owned());
            } else {
                st.fails.push("Arşiv oluşturulamadı".into());
            }
            st.part = 1.0;
            st.done = true;
            sys::notify(message, 0);
            return;
        }

        for (i, path) in targets.iter().enumerate() {
            if cancel.load(Relaxed) {
                break;
            }
            let res = convert_one(kind, path);
            let mut st = STATE.lock().unwrap();
            match res {
                Some(made) => st.made.push(made),
                None => st.fails.push(path.clone()),
            }
            st.part = (i + 1) as f32 / total as f32;
            drop(st);
            sys::notify(message, 0);
        }
        STATE.lock().unwrap().done = true;
        sys::notify(message, 0);
    });

    Work { stop }
}

fn unique_path(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let mut cand = dir.join(format!("{stem}.{ext}"));
    let mut n = 2;
    while cand.exists() {
        cand = dir.join(format!("{stem}_{n}.{ext}"));
        n += 1;
    }
    cand
}

fn convert_one(kind: &str, path: &str) -> Option<String> {
    let p = Path::new(path);
    let dir = p.parent()?;
    let stem = p.file_stem()?.to_string_lossy();
    match kind {
        "kucult" => {
            let dst = unique_path(dir, &format!("{stem}_kucuk"), "jpg");
            image::save_as(path, &dst.to_string_lossy(), "jpg", 1600).then(|| dst.to_string_lossy().into_owned())
        }
        "jpg" | "png" => {
            let dst = unique_path(dir, &stem, kind);
            image::save_as(path, &dst.to_string_lossy(), kind, 0).then(|| dst.to_string_lossy().into_owned())
        }
        "webp" => {
            let dst = unique_path(dir, &stem, "webp");
            run_ff(&["-y", "-i", path, "-quality", "85", &dst.to_string_lossy()]).then(|| dst.to_string_lossy().into_owned())
        }
        "video" => {
            let dst = unique_path(dir, &format!("{stem}_kucuk"), "mp4");
            run_ff(&["-y", "-i", path, "-vcodec", "libx264", "-crf", "28", "-preset", "fast", &dst.to_string_lossy()])
                .then(|| dst.to_string_lossy().into_owned())
        }
        "gif" => {
            let dst = unique_path(dir, &stem, "gif");
            run_ff(&["-y", "-t", "15", "-i", path, "-vf", "fps=12,scale=480:-1:flags=lanczos", &dst.to_string_lossy()])
                .then(|| dst.to_string_lossy().into_owned())
        }
        "mp3" => {
            let dst = unique_path(dir, &stem, "mp3");
            run_ff(&["-y", "-i", path, "-vn", "-b:a", "192k", &dst.to_string_lossy()]).then(|| dst.to_string_lossy().into_owned())
        }
        "wav" => {
            let dst = unique_path(dir, &stem, "wav");
            run_ff(&["-y", "-i", path, "-vn", &dst.to_string_lossy()]).then(|| dst.to_string_lossy().into_owned())
        }
        "belge" => {
            let ok = Command::new("libreoffice")
                .args(["--headless", "--convert-to", "pdf", "--outdir"])
                .arg(dir)
                .arg(path)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success());
            let dst = dir.join(format!("{stem}.pdf"));
            (ok && dst.exists()).then(|| dst.to_string_lossy().into_owned())
        }
        _ => None,
    }
}

fn run_ff(args: &[&str]) -> bool {
    Command::new("ffmpeg")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}
