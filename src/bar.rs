//! Linux Mint Cinnamon panelini güvenli biçimde gizler ve çıkışta (çökme dahil) geri getirir.
//! `panels-enabled` boşaltıldığı için fareyi alta götürünce Cinnamon paneli asla araya girmez.
use crate::shell;
use crate::sys;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

fn enabled_backup_path() -> PathBuf {
    shell::config_dir().join("cinnamon_panels_enabled.bak")
}

fn autohide_backup_path() -> PathBuf {
    shell::config_dir().join("cinnamon_panel_backup.txt")
}

fn gget(key: &str) -> Option<String> {
    let out = Command::new("gsettings").args(["get", "org.cinnamon", key]).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn gset(key: &str, val: &str) {
    let _ = Command::new("gsettings").args(["set", "org.cinnamon", key, val]).status();
}

/// Cinnamon panellerini tamamen gizler (fare alta inince açılmaz); önceki ayarı yedekler.
pub fn hide_cinnamon_panel() {
    let Some(cur) = gget("panels-enabled") else { return };
    if cur == "@as []" || cur == "[]" {
        return;
    }
    let bak = enabled_backup_path();
    if !bak.exists() {
        let _ = fs::write(&bak, &cur);
    }
    gset("panels-enabled", "[]");
}

/// Cinnamon panellerini önceki durumuna geri döndürür.
pub fn restore() {
    let bak = enabled_backup_path();
    if let Ok(orig) = fs::read_to_string(&bak) {
        let orig = orig.trim();
        if !orig.is_empty() && orig != "[]" && orig != "@as []" {
            gset("panels-enabled", orig);
        }
        let _ = fs::remove_file(&bak);
    } else if matches!(gget("panels-enabled").as_deref(), Some("[]" | "@as []")) {
        gset("panels-enabled", "['1:0:bottom']");
    }

    // Eski sürümden kalmış panels-autohide yedeği varsa onu da düzelt
    let old_bak = autohide_backup_path();
    if let Ok(orig) = fs::read_to_string(&old_bak) {
        let orig = orig.trim();
        if !orig.is_empty() {
            gset("panels-autohide", orig);
        }
        let _ = fs::remove_file(&old_bak);
    } else if let Some(cur) = gget("panels-autohide") {
        if cur.contains(":true") {
            gset("panels-autohide", &cur.replace(":true", ":false"));
        }
    }
}

/// MintBar nasıl kapanırsa kapansın Cinnamon panelini geri getiren bağımsız bekçi süreç.
pub fn start_guard(tries: u32) {
    let Ok(exe) = std::env::current_exe() else { return };
    let pid = std::process::id().to_string();
    let tries = tries.to_string();
    // Kendi oturumunda başlat ki ana süreç grubu öldürülse bile bekçi paneli geri getirebilsin
    let launched = Command::new("setsid")
        .arg(&exe)
        .args(["--bekci", &pid, &tries])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .is_ok();
    if !launched {
        let _ = Command::new(&exe)
            .args(["--bekci", &pid, &tries])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
}

/// Ana süreç kapanana kadar bekler, sonra Cinnamon panelini mutlaka geri getirir.
pub fn guard(pid: u32, _tries: u32) {
    while sys::process_alive(pid) {
        std::thread::sleep(Duration::from_millis(350));
    }
    restore();
}
