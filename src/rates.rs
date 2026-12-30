//! Günlük kurlar: Merkez Bankası'nın herkese açık XML dosyası (`curl`).
use crate::calc::{read_rates, Rates};
use crate::index::now;
use crate::shell::{read_setting, write_setting};
use crate::sys;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Mutex;

#[derive(Clone, Default)]
pub struct Table {
    pub day: String,
    pub rates: Rates,
    read: u32,
}

static TABLE: Mutex<Option<Table>> = Mutex::new(None);
static BUSY: AtomicBool = AtomicBool::new(false);

pub fn table() -> Table {
    TABLE.lock().unwrap().get_or_insert_with(|| saved().unwrap_or_default()).clone()
}

fn saved() -> Option<Table> {
    let text = read_setting("Kurlar")?;
    let mut lines = text.lines();
    let (read, day) = lines.next()?.split_once(' ')?;
    let rates = lines
        .filter_map(|l| l.split_once(' '))
        .filter_map(|(c, v)| Some((c.into(), v.parse().ok()?)))
        .collect();
    Some(Table { day: day.into(), rates, read: read.parse().ok()? })
}

/// Eskidiyse arka planda yeniler; bitince `message` bildirilir.
pub fn refresh(message: u32) {
    if now().saturating_sub(table().read) < 3 * 3600 || BUSY.swap(true, Relaxed) {
        return;
    }
    let _ = std::thread::Builder::new().stack_size(256 * 1024).spawn(move || {
        if let Some(xml) = download() {
            let rates = read_rates(&xml);
            if !rates.is_empty() {
                let day = xml
                    .split("Tarih=\"")
                    .nth(1)
                    .and_then(|s| s.split('"').next())
                    .unwrap_or("")
                    .to_string();
                let lines: Vec<String> = rates.iter().map(|(c, v)| format!("{c} {v}")).collect();
                write_setting("Kurlar", &format!("{} {day}\n{}", now(), lines.join("\n")));
                *TABLE.lock().unwrap() = Some(Table { day, rates, read: now() });
            }
        }
        BUSY.store(false, Relaxed);
        sys::notify(message, 0);
    });
}

fn download() -> Option<String> {
    let out = Command::new("curl")
        .args(["-fsSL", "--max-time", "8", "https://www.tcmb.gov.tr/kurlar/today.xml"])
        .output()
        .ok()?;
    if out.status.success() && out.stdout.len() < 600_000 {
        Some(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        None
    }
}
