//! Hızlı Linux ev dizini dosya dizini: arka planda taranır, anında aranır.
use crate::shell;
use crate::start::fold;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::RwLock;
use std::time::{SystemTime, UNIX_EPOCH};

pub const KINDS: [&str; 6] = ["Hepsi", "Klasör", "Belge", "Resim", "Medya", "Kod"];

#[derive(Clone, Debug)]
pub struct Hit {
    pub path: String,
    pub name: String,
    pub folder: bool,
    pub size: u64,
    pub time: u32,
}

#[derive(Clone, Default)]
pub struct Answer {
    pub hits: Vec<Hit>,
    pub scanning: bool,
}

#[derive(Clone)]
struct Entry {
    path: String,
    name: String,
    fold: String,
    ext: String,
    folder: bool,
    size: u64,
    time: u32,
}

static ITEMS: RwLock<Vec<Entry>> = RwLock::new(Vec::new());
static SCANNING: AtomicBool = AtomicBool::new(false);
static WARMED: AtomicBool = AtomicBool::new(false);

pub fn now() -> u32 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as u32)
}

fn skipped(name: &str) -> bool {
    name.starts_with('.')
        || matches!(
            name,
            "node_modules" | "target" | "__pycache__" | "venv" | ".venv" | "Cache" | "cache" | "snap" | "Trash"
        )
}

/// Arka planda kullanıcı klasörlerini tarar (en fazla 40.000 öğe, derinlik 5).
pub fn warm() {
    if WARMED.swap(true, Relaxed) {
        return;
    }
    SCANNING.store(true, Relaxed);
    let _ = std::thread::Builder::new().stack_size(512 * 1024).spawn(|| {
        let home = shell::home_dir();
        let mut collected = Vec::with_capacity(4096);
        let mut stack: Vec<(PathBuf, usize)> = vec![(home, 0)];
        while let Some((dir, depth)) = stack.pop() {
            if collected.len() >= 40_000 {
                break;
            }
            let Ok(rd) = fs::read_dir(&dir) else { continue };
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if skipped(&name) {
                    continue;
                }
                let path = e.path();
                let Ok(meta) = fs::symlink_metadata(&path) else { continue };
                if meta.file_type().is_symlink() {
                    continue;
                }
                let folder = meta.is_dir();
                let time = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_secs() as u32);
                let ext = if folder {
                    String::new()
                } else {
                    Path::new(&name).extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default()
                };
                collected.push(Entry {
                    path: path.to_string_lossy().into_owned(),
                    fold: fold(&name),
                    name,
                    ext,
                    folder,
                    size: meta.len(),
                    time,
                });
                if folder && depth < 5 {
                    stack.push((path, depth + 1));
                }
            }
        }
        *ITEMS.write().unwrap() = collected;
        SCANNING.store(false, Relaxed);
    });
}

fn matches_kind(e: &Entry, kind: usize) -> bool {
    match kind {
        0 => true,
        1 => e.folder,
        2 => matches!(e.ext.as_str(), "pdf" | "doc" | "docx" | "odt" | "txt" | "md" | "xls" | "xlsx" | "ods" | "ppt" | "pptx" | "csv"),
        3 => matches!(e.ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" | "bmp" | "ico"),
        4 => matches!(e.ext.as_str(), "mp3" | "wav" | "flac" | "ogg" | "opus" | "m4a" | "mp4" | "mkv" | "webm" | "avi" | "mov"),
        5 => matches!(e.ext.as_str(), "rs" | "py" | "js" | "ts" | "tsx" | "c" | "cpp" | "h" | "go" | "java" | "sh" | "toml" | "json" | "yaml" | "yml" | "html" | "css"),
        _ => true,
    }
}

pub fn search(query: &str, kind: usize) -> Answer {
    let q = fold(query);
    let words: Vec<&str> = q.split_whitespace().collect();
    let list = ITEMS.read().unwrap();
    let mut scored: Vec<(i32, &Entry)> = vec![];
    for e in list.iter() {
        if !matches_kind(e, kind) {
            continue;
        }
        let score = if words.is_empty() {
            (e.time / 3600) as i32
        } else if words.iter().all(|w| e.fold.contains(w)) {
            let mut s = 100;
            if e.fold == q {
                s += 500;
            } else if e.fold.starts_with(words[0]) {
                s += 250;
            }
            if e.folder {
                s += 20;
            }
            s + ((e.time / 86400) as i32).min(100)
        } else {
            continue;
        };
        scored.push((score, e));
    }
    scored.sort_by(|a, b| b.0.cmp(&a.0));
    let hits = scored
        .into_iter()
        .take(30)
        .map(|(_, e)| Hit {
            path: e.path.clone(),
            name: e.name.clone(),
            folder: e.folder,
            size: e.size,
            time: e.time,
        })
        .collect();
    Answer { hits, scanning: SCANNING.load(Relaxed) }
}
