//! Linux sensörleri: `/sys/class/hwmon` (GPU ve CPU sıcaklığı) ile `/sys/class/power_supply` (pil ve kablosuz cihazlar).
use crate::sys;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering::Relaxed};
use std::time::Duration;

/// Bilinmiyorsa -1. Pillerde alt 8 bit yüzde, `CHARGING` biti şarj.
pub static HEADSET: AtomicI32 = AtomicI32::new(-1); // veya dizüstü pili
pub static KEYBOARD: AtomicI32 = AtomicI32::new(-1); // veya CPU sıcaklığı / ikinci pil
pub static GPU: AtomicI32 = AtomicI32::new(-1);
pub static CPU: AtomicI32 = AtomicI32::new(-1);
pub static VISIBLE: AtomicBool = AtomicBool::new(true);
pub const CHARGING: i32 = 0x100;

pub fn start(message: u32) {
    let _ = std::thread::Builder::new().stack_size(128 * 1024).spawn(move || loop {
        if VISIBLE.load(Relaxed) {
            let mut changed = false;
            let mut set = |slot: &AtomicI32, v: i32| changed |= slot.swap(v, Relaxed) != v;

            set(&GPU, read_gpu_temp().unwrap_or(-1));
            set(&CPU, read_cpu_temp().unwrap_or(-1));

            let (bat1, bat2) = read_batteries();
            set(&HEADSET, bat1.unwrap_or(-1));
            set(&KEYBOARD, bat2.unwrap_or(-1));

            if changed {
                sys::notify(message, 0);
            }
        }
        std::thread::sleep(Duration::from_secs(3));
    });
}

fn read_hwmon_temp(names: &[&str]) -> Option<i32> {
    let entries = fs::read_dir("/sys/class/hwmon").ok()?;
    for entry in entries.flatten() {
        let dir = entry.path();
        let name = fs::read_to_string(dir.join("name")).unwrap_or_default().trim().to_lowercase();
        if names.iter().any(|n| name.contains(n)) {
            for idx in 1..=4 {
                let p = dir.join(format!("temp{idx}_input"));
                if let Ok(raw) = fs::read_to_string(p) {
                    if let Ok(mc) = raw.trim().parse::<i32>() {
                        if mc > 0 && mc < 150_000 {
                            return Some((mc + 500) / 1000);
                        }
                    }
                }
            }
        }
    }
    None
}

fn read_gpu_temp() -> Option<i32> {
    if let Some(t) = read_hwmon_temp(&["amdgpu", "nouveau", "radeon", "i915", "xe", "nvidia"]) {
        return Some(t);
    }
    // NVIDIA tescilli sürücüsü için nvidia-smi
    let out = Command::new("nvidia-smi")
        .args(["--query-gpu=temperature.gpu", "--format=csv,noheader,nounits"])
        .output()
        .ok()?;
    if out.status.success() {
        if let Ok(t) = String::from_utf8_lossy(&out.stdout).trim().parse::<i32>() {
            if t > 0 && t < 150 {
                return Some(t);
            }
        }
    }
    None
}

fn read_cpu_temp() -> Option<i32> {
    read_hwmon_temp(&["coretemp", "k10temp", "zenpower", "cpu_thermal", "acpitz"])
}

/// Sistemdeki pilleri (dizüstü, kablosuz kulaklık/klavye/fare) okur.
fn read_batteries() -> (Option<i32>, Option<i32>) {
    let mut primary = None;
    let mut secondary = None;
    let Ok(entries) = fs::read_dir("/sys/class/power_supply") else { return (None, None) };
    for entry in entries.flatten() {
        let dir = entry.path();
        let kind = fs::read_to_string(dir.join("type")).unwrap_or_default().trim().to_lowercase();
        if kind != "battery" {
            continue;
        }
        let cap = fs::read_to_string(dir.join("capacity"))
            .ok()
            .and_then(|s| s.trim().parse::<i32>().ok())
            .filter(|&v| (0..=100).contains(&v));
        let Some(pct) = cap else { continue };
        let status = fs::read_to_string(dir.join("status")).unwrap_or_default().trim().to_lowercase();
        let val = pct | if status == "charging" { CHARGING } else { 0 };
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if name.starts_with("bat") || Path::new(&dir).join("energy_now").exists() {
            if primary.is_none() {
                primary = Some(val);
            } else if secondary.is_none() {
                secondary = Some(val);
            }
        } else if secondary.is_none() {
            secondary = Some(val);
        } else if primary.is_none() {
            primary = Some(val);
        }
    }
    (primary, secondary)
}
