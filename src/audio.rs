//! Linux Mint ses yönetimi: PulseAudio / PipeWire (`pactl`) üzerinden bütün çıkışlar, ses seviyesi ve uygulama mikseri.
use std::process::Command;

#[derive(Clone, Debug)]
pub struct Output {
    pub id: String,
    pub name: String,
    pub current: bool,
}

#[derive(Clone, Debug)]
pub struct AppSound {
    pub key: String,
    pub name: String,
    pub level: f32,
    pub ids: Vec<u32>,
}

impl AppSound {
    pub fn mute(&mut self) {
        let quiet = self.level > 0.005;
        for id in &self.ids {
            let _ = Command::new("pactl")
                .args(["set-sink-input-mute", &id.to_string(), if quiet { "1" } else { "0" }])
                .status();
        }
        self.level = if quiet { 0.0 } else { 0.65 };
        if !quiet {
            self.set(0.65);
        }
    }

    pub fn set(&mut self, level: f32) {
        self.level = level.clamp(0.0, 1.0);
        let pct = format!("{}%", (self.level * 100.0).round() as u32);
        let mute = if self.level < 0.005 { "1" } else { "0" };
        for id in &self.ids {
            let s = id.to_string();
            let _ = Command::new("pactl").args(["set-sink-input-volume", &s, &pct]).status();
            let _ = Command::new("pactl").args(["set-sink-input-mute", &s, mute]).status();
        }
    }
}

fn run_pactl(args: &[&str]) -> Option<String> {
    let out = Command::new("pactl").env("LC_ALL", "C").args(args).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

pub fn default_id() -> Option<String> {
    run_pactl(&["get-default-sink"]).map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// Bilgisayardaki bütün etkin ses çıkışları.
pub fn outputs() -> Vec<Output> {
    let now = default_id().unwrap_or_default();
    let Some(text) = run_pactl(&["list", "sinks"]) else { return vec![] };
    let mut out = vec![];
    let (mut id, mut desc) = (String::new(), String::new());
    let flush = |out: &mut Vec<Output>, id: &mut String, desc: &mut String| {
        if !id.is_empty() {
            let name = if desc.is_empty() { id.clone() } else { short(desc) };
            out.push(Output { current: *id == now, id: std::mem::take(id), name });
            desc.clear();
        }
    };
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with("Sink #") {
            flush(&mut out, &mut id, &mut desc);
        } else if let Some(v) = t.strip_prefix("Name:") {
            id = v.trim().to_string();
        } else if let Some(v) = t.strip_prefix("Description:") {
            desc = v.trim().to_string();
        }
    }
    flush(&mut out, &mut id, &mut desc);
    out
}

fn short(name: &str) -> String {
    let s = name.replace("Analog Stereo", "Analog").replace("Digital Stereo", "Dijital");
    if s.chars().count() > 28 {
        format!("{}…", s.chars().take(27).collect::<String>())
    } else {
        s
    }
}

pub fn set_default(id: &str) -> bool {
    let ok = Command::new("pactl").args(["set-default-sink", id]).status().is_ok_and(|s| s.success());
    // Çalan mevcut uygulamaları da yeni çıkışa taşı
    if ok {
        if let Some(list) = run_pactl(&["list", "short", "sink-inputs"]) {
            for line in list.lines() {
                if let Some(idx) = line.split_whitespace().next() {
                    let _ = Command::new("pactl").args(["move-sink-input", idx, id]).status();
                }
            }
        }
    }
    ok
}

/// 0..1; sessizdeyse 0.
pub fn volume() -> f32 {
    if run_pactl(&["get-sink-mute", "@DEFAULT_SINK@"]).is_some_and(|s| s.contains("yes")) {
        return 0.0;
    }
    let Some(s) = run_pactl(&["get-sink-volume", "@DEFAULT_SINK@"]) else { return 0.5 };
    parse_percent(&s).unwrap_or(0.5)
}

pub fn set_volume(level: f32) {
    let level = level.clamp(0.0, 1.0);
    let pct = format!("{}%", (level * 100.0).round() as u32);
    let _ = Command::new("pactl").args(["set-sink-volume", "@DEFAULT_SINK@", &pct]).status();
    let _ = Command::new("pactl")
        .args(["set-sink-mute", "@DEFAULT_SINK@", if level < 0.005 { "1" } else { "0" }])
        .status();
}

fn parse_percent(s: &str) -> Option<f32> {
    let part = s.split('%').next()?;
    let digits: String = part.chars().rev().take_while(|c| c.is_ascii_digit()).collect();
    let num: f32 = digits.chars().rev().collect::<String>().parse().ok()?;
    Some((num / 100.0).clamp(0.0, 1.5).min(1.0))
}

/// Şu an ses üreten uygulamalar.
pub fn apps() -> Vec<AppSound> {
    let Some(text) = run_pactl(&["list", "sink-inputs"]) else { return vec![] };
    let mut all: Vec<AppSound> = vec![];
    let (mut cur_id, mut cur_name, mut cur_bin, mut cur_vol, mut cur_mute) = (None::<u32>, String::new(), String::new(), 1.0f32, false);
    let push = |all: &mut Vec<AppSound>, id: &mut Option<u32>, name: &mut String, bin: &mut String, vol: f32, mute: bool| {
        let Some(num) = id.take() else { return };
        let key = if !bin.is_empty() { bin.to_lowercase() } else { name.to_lowercase() };
        let label = if !name.is_empty() { name.clone() } else { key.clone() };
        let level = if mute { 0.0 } else { vol };
        if !key.is_empty() {
            match all.iter_mut().find(|a| a.key == key) {
                Some(a) => a.ids.push(num),
                None => all.push(AppSound { key, name: label, level, ids: vec![num] }),
            }
        }
        name.clear();
        bin.clear();
    };
    for line in text.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("Sink Input #") {
            push(&mut all, &mut cur_id, &mut cur_name, &mut cur_bin, cur_vol, cur_mute);
            cur_id = rest.trim().parse().ok();
            (cur_vol, cur_mute) = (1.0, false);
        } else if let Some(v) = t.strip_prefix("Mute:") {
            cur_mute = v.trim() == "yes";
        } else if t.starts_with("Volume:") {
            if let Some(p) = parse_percent(t) {
                cur_vol = p;
            }
        } else if let Some(v) = t.strip_prefix("application.name =") {
            cur_name = v.trim().trim_matches('"').to_string();
        } else if let Some(v) = t.strip_prefix("application.process.binary =") {
            cur_bin = v.trim().trim_matches('"').to_string();
        }
    }
    push(&mut all, &mut cur_id, &mut cur_name, &mut cur_bin, cur_vol, cur_mute);
    all.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    all.truncate(12);
    all
}
