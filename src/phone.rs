//! Telefonla dosya alışverişi: karekodu okutan telefon ya İndirilenler'e dosya gönderir ya da raftan indirir.
//! Yalnız pencere açıkken, yerel Wi-Fi ağında, her açılışta değişen rastgele anahtarla çalışır.
use crate::find::size_text;
use crate::gfx::*;
use crate::shell;
use crate::sys;
use crate::theme::*;
use crate::views::*;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, Ipv4Addr, TcpListener, TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Default, Clone)]
struct State {
    address: String,
    name: String,
    part: f32,
    busy: bool,
    fresh: Vec<String>,
    count: usize,
    failed: String,
}

static STATE: Mutex<State> = Mutex::new(State {
    address: String::new(),
    name: String::new(),
    part: 0.0,
    busy: false,
    fresh: vec![],
    count: 0,
    failed: String::new(),
});

const WIDTH: f32 = 312.0;
const CODE: f32 = 234.0;
const PAGE: &str = include_str!("telefon.html");

pub struct Phone {
    stop: Option<Arc<AtomicBool>>,
    seen: Instant,
    code: Option<(String, Bitmap)>,
    hover: bool,
    send: Vec<String>,
}

impl Phone {
    pub fn new() -> Phone {
        Phone { stop: None, seen: Instant::now(), code: None, hover: false, send: vec![] }
    }

    pub fn open(&mut self, message: u32, send: Vec<String>) {
        if self.send != send {
            self.stop();
            self.send = send;
        }
        self.seen = Instant::now();
        self.hover = false;
        if self.stop.is_none() {
            let flag = Arc::new(AtomicBool::new(false));
            if start_server(flag.clone(), message, self.send.clone()) {
                self.stop = Some(flag);
            } else {
                STATE.lock().unwrap().failed = "Yerel ağ adresi bulunamadı.".into();
            }
        }
    }

    pub fn rest(&mut self, shown: bool) {
        if shown || STATE.lock().unwrap().busy {
            self.seen = Instant::now();
        } else if self.stop.is_some() && self.seen.elapsed().as_secs() > 120 {
            self.stop();
        }
    }

    pub fn stop(&mut self) {
        if let Some(f) = self.stop.take() {
            f.store(true, Relaxed);
        }
        self.code = None;
        *STATE.lock().unwrap() = State::default();
    }

    pub fn receive(&mut self) -> Vec<String> {
        std::mem::take(&mut STATE.lock().unwrap().fresh)
    }

    fn button(&self) -> Rect {
        rect(16.0, self.size().1 - 46.0, WIDTH - 32.0, 32.0)
    }
}

impl Drop for Phone {
    fn drop(&mut self) {
        self.stop();
    }
}

impl View for Phone {
    fn size(&self) -> (f32, f32) {
        (WIDTH, 420.0)
    }
    fn moved(&mut self, _: f32, y: f32) -> bool {
        let now = y >= self.button().top;
        std::mem::replace(&mut self.hover, now) != now
    }
    fn left(&mut self) -> bool {
        std::mem::take(&mut self.hover)
    }
    fn click(&mut self, _: f32, y: f32) -> Option<Act> {
        (y >= self.button().top).then(|| {
            let sent = !self.send.is_empty();
            self.stop();
            if sent { Act::Shelf } else { Act::Files }
        })
    }
    fn paint(&mut self, g: &Gfx) {
        let p = pal();
        let (w, h) = self.size();
        let s = STATE.lock().unwrap().clone();
        g.panel(rect(0.0, 0.0, w, h), 20.0);
        let send = !self.send.is_empty();
        g.text(if send { "Telefona gönder" } else { "Telefondan al" }, &g.value, rect(18.0, 10.0, w - 36.0, 28.0), p.text);
        let frame = rect((w - CODE) / 2.0, 46.0, CODE, CODE);
        g.fill(frame, 16.0, Color(1.0, 1.0, 1.0, 1.0));
        if self.code.as_ref().is_none_or(|c| c.0 != s.address) {
            self.code = crate::qr::picture(&s.address, 6)
                .filter(|_| !s.address.is_empty())
                .and_then(|(b, bw, bh)| Some((s.address.clone(), g.bitmap(&b, bw, bh)?)));
        }
        if let Some((_, b)) = &self.code {
            g.image(b, rect(frame.left + 6.0, frame.top + 6.0, CODE - 12.0, CODE - 12.0), 1.0);
        }
        let line = |y: f32, t: &str, c: Color| g.text(t, &g.middle, rect(14.0, y, w - 28.0, 20.0), c);
        if !s.failed.is_empty() {
            line(290.0, &s.failed, p.bad);
        } else if s.busy {
            line(290.0, &s.name, p.text);
        } else if send && s.count > 0 {
            line(290.0, &format!("{} dosyanın {} tanesi gitti.", self.send.len(), s.count), p.text);
        } else if s.count > 0 {
            line(290.0, &format!("{} dosya geldi, İndirilenler'de.", s.count), p.text);
        } else if send {
            line(290.0, &format!("{} dosya hazır, kamerayla okut", self.send.len()), p.text);
        } else {
            line(290.0, "Telefonun kamerasıyla okut", p.text);
        }
        if s.busy {
            let bar = rect(40.0, 322.0, w - 80.0, 5.0);
            g.fill(bar, 2.5, p.text.alpha(0.14));
            g.fill(rect(bar.left, bar.top, (bar.width() * s.part).max(5.0), 5.0), 2.5, p.accent);
        } else if !s.address.is_empty() {
            line(316.0, &s.address.replace("http://", ""), p.faint);
        }
        line(342.0, "İkisi aynı Wi-Fi ağında olmalı", p.faint);
        let btn = self.button();
        g.fill(btn, round(10.0, 32.0), p.text.alpha(if self.hover { 0.16 } else { 0.08 }));
        g.text("Kapat", &g.middle, btn, p.text);
    }
}

fn local_ip() -> Option<Ipv4Addr> {
    let sock = UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("192.168.1.1:80").or_else(|_| sock.connect("10.0.0.1:80")).or_else(|_| sock.connect("8.8.8.8:80")).ok()?;
    match sock.local_addr().ok()?.ip() {
        IpAddr::V4(ip) if !ip.is_loopback() => Some(ip),
        _ => None,
    }
}

fn random_token() -> String {
    let mut b = [0u8; 6];
    if let Ok(mut f) = File::open("/dev/urandom") {
        let _ = f.read_exact(&mut b);
    }
    b.iter().map(|v| format!("{v:02x}")).collect()
}

fn start_server(stop: Arc<AtomicBool>, message: u32, send: Vec<String>) -> bool {
    let Some(ip) = local_ip() else { return false };
    let Ok(listener) = TcpListener::bind((ip, 0)) else { return false };
    let Ok(port) = listener.local_addr().map(|a| a.port()) else { return false };
    let _ = listener.set_nonblocking(true);
    let secret = random_token();
    let url = format!("http://{ip}:{port}/{secret}/");
    {
        let mut st = STATE.lock().unwrap();
        *st = State::default();
        st.address = url;
    }
    sys::notify(message, 0);

    let _ = std::thread::Builder::new().stack_size(512 * 1024).spawn(move || {
        let downloads = shell::downloads_dir();
        while !stop.load(Relaxed) {
            match listener.accept() {
                Ok((stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
                    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));
                    handle_client(stream, &secret, &downloads, &send, message);
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(60));
                }
                Err(_) => break,
            }
        }
    });
    true
}

fn handle_client(mut stream: TcpStream, secret: &str, downloads: &Path, send: &[String], message: u32) {
    let mut reader = BufReader::new(stream.try_clone().unwrap_or_else(|_| stream.try_clone().unwrap()));
    let mut first = String::new();
    if reader.read_line(&mut first).is_err() {
        return;
    }
    let parts: Vec<&str> = first.split_whitespace().collect();
    if parts.len() < 2 {
        return;
    }
    let (method, path) = (parts[0], parts[1]);
    let mut content_len: usize = 0;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            if k.eq_ignore_ascii_case("content-length") {
                content_len = v.trim().parse().unwrap_or(0);
            }
        }
    }

    let prefix = format!("/{secret}/");
    let Some(rest) = path.strip_prefix(&prefix) else {
        let _ = write!(stream, "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return;
    };

    if method == "GET" && rest.is_empty() {
        if send.is_empty() {
            let body = PAGE.as_bytes();
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(body);
        } else {
            let body = build_send_html(send);
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(body.as_bytes());
        }
        return;
    }

    if method == "GET" && !send.is_empty() {
        if let Some(idx_str) = rest.strip_prefix("indir/") {
            if let Ok(idx) = idx_str.parse::<usize>() {
                if let Some(fpath) = send.get(idx) {
                    if let Ok(mut f) = File::open(fpath) {
                        let len = f.metadata().map(|m| m.len()).unwrap_or(0);
                        let name = Path::new(fpath).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "dosya".into());
                        let _ = write!(
                            stream,
                            "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=\"{}\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            name.replace('"', "_"),
                            len
                        );
                        let _ = std::io::copy(&mut f, &mut stream);
                        STATE.lock().unwrap().count += 1;
                        sys::notify(message, 0);
                        return;
                    }
                }
            }
        }
    }

    if method == "POST" && send.is_empty() && rest.starts_with("yukle") {
        let raw_name = rest.split_once("ad=").map(|(_, v)| percent_decode(v)).unwrap_or_else(|| "dosya".into());
        let safe_name = Path::new(&raw_name)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|n| !n.is_empty() && n != "." && n != "..")
            .unwrap_or_else(|| "dosya".into());

        if let Some(free) = sys::disk_free_bytes(&downloads.to_string_lossy()) {
            if (content_len as u64) + 10_000_000 > free {
                let _ = write!(stream, "HTTP/1.1 507 Insufficient Storage\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                return;
            }
        }

        let dst = unique_download(downloads, &safe_name);
        let tmp = dst.with_extension("mintbar.part");
        {
            let mut st = STATE.lock().unwrap();
            st.busy = true;
            st.name = safe_name.clone();
            st.part = 0.0;
        }
        sys::notify(message, 0);

        let ok = (|| -> std::io::Result<()> {
            let mut out = File::create(&tmp)?;
            let mut buf = [0u8; 32 * 1024];
            let mut got = 0usize;
            while got < content_len {
                let want = (content_len - got).min(buf.len());
                let n = reader.read(&mut buf[..want])?;
                if n == 0 {
                    break;
                }
                out.write_all(&buf[..n])?;
                got += n;
                if content_len > 0 {
                    STATE.lock().unwrap().part = got as f32 / content_len as f32;
                }
            }
            out.flush()?;
            fs::rename(&tmp, &dst)?;
            Ok(())
        })()
        .is_ok();

        {
            let mut st = STATE.lock().unwrap();
            st.busy = false;
            if ok {
                st.count += 1;
                st.fresh.push(dst.to_string_lossy().into_owned());
            } else {
                let _ = fs::remove_file(&tmp);
            }
        }
        sys::notify(message, 0);
        let code = if ok { "200 OK" } else { "500 Error" };
        let _ = write!(stream, "HTTP/1.1 {code}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    }
}

fn build_send_html(files: &[String]) -> String {
    let mut rows = String::new();
    for (i, p) in files.iter().enumerate() {
        let name = Path::new(p).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.clone());
        let sz = fs::metadata(p).map(|m| size_text(m.len())).unwrap_or_default();
        rows.push_str(&format!(
            "<li><a href='indir/{i}' style='color:#f4f3ef;text-decoration:none;display:flex;justify-content:space-between;gap:12px'><span>{}</span><span style='color:#a9abb0'>{}</span></a></li>",
            name.replace('<', "&lt;"),
            sz
        ));
    }
    format!(
        "<!DOCTYPE html><html lang='tr'><head><meta charset='utf-8'><meta name='viewport' content='width=device-width,initial-scale=1'><title>MintBar — Dosya İndir</title><style>body{{margin:0;background:#1b1c1f;color:#f4f3ef;font:17px/1.4 system-ui,sans-serif;padding:28px 20px;max-width:560px;margin:auto}}ul{{list-style:none;padding:0}}li{{background:#26282c;border-radius:14px;padding:14px 16px;margin-bottom:10px}}</style></head><body><h1>Telefona indir</h1><ul>{rows}</ul></body></html>"
    )
}

fn unique_download(dir: &Path, name: &str) -> PathBuf {
    let cand = dir.join(name);
    if !cand.exists() {
        return cand;
    }
    let stem = Path::new(name).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| name.into());
    let ext = Path::new(name).extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    for n in 2..1000 {
        let p = dir.join(format!("{stem}_{n}{ext}"));
        if !p.exists() {
            return p;
        }
    }
    dir.join(format!("{stem}_{}{ext}", std::process::id()))
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}
