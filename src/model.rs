//! 3MF ve STL (3D baskı) dosyasını döndürülebilir olarak gösterir.
//! Dosyayı ayrı süreç okur (bozuk ya da dev dosya adaları düşürmesin); çizim ekran kartsız, kendimizin.
use crate::gfx::*;
use crate::office::Zip;
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc::channel;
use std::sync::Arc;
use std::time::Duration;

const MOST_TRIANGLES: usize = 4_000_000;
const MOST_PART: usize = 512 << 20; // bir model parçasının açılmış hali

pub type Triangle = [[f32; 3]; 3];

pub struct Mesh {
    pub triangles: Vec<Triangle>,
    center: [f32; 3],
    radius: f32,
    pub size: [f32; 3], // mm
}

impl Mesh {
    pub fn new(triangles: Vec<Triangle>) -> Option<Mesh> {
        let (mut low, mut high) = ([f32::MAX; 3], [f32::MIN; 3]);
        for p in triangles.iter().flatten() {
            for i in 0..3 {
                (low[i], high[i]) = (low[i].min(p[i]), high[i].max(p[i]));
            }
        }
        let size = [high[0] - low[0], high[1] - low[1], high[2] - low[2]];
        let radius = size.iter().map(|s| s * s).sum::<f32>().sqrt() / 2.0;
        let center = [(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0, (low[2] + high[2]) / 2.0];
        (radius > 0.0 && radius.is_finite()).then_some(Mesh { triangles, center, radius, size })
    }
}

/// Okuyan süreci çalıştırır; en çok 40 saniye bekler.
pub fn load(path: &str) -> Option<Arc<Mesh>> {
    let mut run = Command::new(std::env::current_exe().ok()?)
        .args(["--3mf", path])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut out = run.stdout.take()?;
    let (send, done) = channel();
    std::thread::spawn(move || {
        let mut b = vec![];
        let _ = out.read_to_end(&mut b);
        let _ = send.send(b);
    });
    let got = done.recv_timeout(Duration::from_secs(40));
    let _ = run.kill();
    let _ = run.wait();
    let b = got.ok()?;
    let count = u32::from_le_bytes(b.get(..4)?.try_into().ok()?) as usize;
    if count > MOST_TRIANGLES || b.len() != 4 + count * 36 {
        return None;
    }
    let triangles = b[4..]
        .chunks_exact(36)
        .map(|t| std::array::from_fn(|v| std::array::from_fn(|a| f32::from_le_bytes(t[v * 12 + a * 4..][..4].try_into().unwrap()))))
        .collect();
    Mesh::new(triangles).map(Arc::new)
}

/// Bu yol gösterebildiğimiz bir 3D model mi?
pub fn is_model(path: &str) -> bool {
    let p = path.to_lowercase();
    p.ends_with(".3mf") || p.ends_with(".stl")
}

/// İkili ya da yazı biçimli STL.
fn stl(b: &[u8]) -> Vec<Triangle> {
    let count = b.get(80..84).map_or(0, |c| u32::from_le_bytes(c.try_into().unwrap()) as usize);
    let binary = count > 0 && b.len() >= 84 + count.saturating_mul(50);
    // "solid" ile başlayan ikili dosyalar da var; yazı biçimini içindeki kelimeler ele verir
    let text = b.starts_with(b"solid") && b[..b.len().min(1024)].windows(5).any(|w| w == b"facet");
    if binary && !text {
        return b[84..]
            .chunks_exact(50)
            .take(count.min(MOST_TRIANGLES))
            .map(|t| std::array::from_fn(|v| std::array::from_fn(|a| f32::from_le_bytes(t[12 + v * 12 + a * 4..][..4].try_into().unwrap()))))
            .collect();
    }
    let mut out = vec![];
    let mut corners = vec![];
    for line in String::from_utf8_lossy(b).lines() {
        let Some(rest) = line.trim_start().strip_prefix("vertex") else { continue };
        let n: Vec<f32> = rest.split_whitespace().filter_map(|v| v.parse().ok()).collect();
        if let Ok(p) = <[f32; 3]>::try_from(n) {
            corners.push(p);
        }
        if let Ok(t) = <Triangle>::try_from(corners.as_slice()) {
            out.push(t);
            corners.clear();
            if out.len() >= MOST_TRIANGLES {
                break;
            }
        }
    }
    out
}

/// `--3mf yol`: üçgenleri çıktıya yazar.
pub fn print(path: &str) {
    let triangles = if path.to_lowercase().ends_with(".stl") {
        let fits = std::fs::metadata(path).is_ok_and(|m| m.len() <= MOST_PART as u64);
        fits.then(|| std::fs::read(path).ok()).flatten().map(|b| stl(&b))
    } else {
        File::open(path).ok().and_then(Zip::open).map(|mut z| read(&mut z))
    };
    let Some(triangles) = triangles else { return };
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    let _ = out.write_all(&(triangles.len() as u32).to_le_bytes());
    for v in triangles.iter().flatten().flatten() {
        if out.write_all(&v.to_le_bytes()).is_err() {
            return;
        }
    }
    let _ = out.flush();
}

// ---- Okuma ----

/// 4x3 dönüşüm, 3MF sırasıyla (satır vektörü).
type Matrix = [f32; 12];
const SAME: Matrix = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0];

fn apply(m: &Matrix, p: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|i| p[0] * m[i] + p[1] * m[3 + i] + p[2] * m[6 + i] + m[9 + i])
}

/// Önce `a`, sonra `b`.
fn chain(a: &Matrix, b: &Matrix) -> Matrix {
    let mut out = [0.0; 12];
    for r in 0..4 {
        for c in 0..3 {
            out[r * 3 + c] = (0..3).map(|k| a[r * 3 + k] * b[k * 3 + c]).sum::<f32>() + if r == 3 { b[9 + c] } else { 0.0 };
        }
    }
    out
}

#[derive(Default)]
struct Object {
    points: Vec<[f32; 3]>,
    faces: Vec<[u32; 3]>,
    parts: Vec<(String, u32, Matrix)>, // dosya (boşsa aynısı), nesne, yeri
}

#[derive(Default)]
struct Sheet {
    objects: HashMap<u32, Object>,
    build: Vec<(String, u32, Matrix)>,
}

/// Etiketin `key="..."` değeri; önek (p:path) sayılmaz.
fn value<'a>(tag: &'a str, key: &str) -> Option<&'a str> {
    let mut rest = tag;
    loop {
        let (name, after) = rest.split_once('=')?;
        let quote = after.trim_start().chars().next()?;
        let (found, next) = after.trim_start().get(1..)?.split_once(quote)?;
        let name = name.split_whitespace().last().unwrap_or("");
        if name.rsplit(':').next() == Some(key) {
            return Some(found);
        }
        rest = next;
    }
}

fn number<T: std::str::FromStr>(tag: &str, key: &str) -> Option<T> {
    value(tag, key)?.trim().parse().ok()
}

fn place(tag: &str) -> Matrix {
    let Some(t) = value(tag, "transform") else { return SAME };
    let n: Vec<f32> = t.split_whitespace().filter_map(|v| v.parse().ok()).collect();
    n.try_into().unwrap_or(SAME)
}

fn parse(xml: &str) -> Sheet {
    let mut sheet = Sheet::default();
    let (mut id, mut now) = (None, Object::default());
    for chunk in xml.split('<').skip(1) {
        let tag = chunk.split_once('>').map_or(chunk, |t| t.0);
        let name = tag.split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or("");
        let name = if tag.starts_with('/') { tag } else { name.rsplit(':').next().unwrap_or("") };
        let file = || value(tag, "path").map_or(String::new(), |p| p.trim_start_matches('/').to_string());
        match name {
            "object" => (id, now) = (number(tag, "id"), Object::default()),
            "vertex" => {
                let p = |k| number::<f32>(tag, k).unwrap_or(0.0);
                now.points.push([p("x"), p("y"), p("z")]);
            }
            "triangle" => {
                if let (Some(a), Some(b), Some(c)) = (number(tag, "v1"), number(tag, "v2"), number(tag, "v3")) {
                    now.faces.push([a, b, c]);
                }
            }
            "component" => now.parts.extend(number(tag, "objectid").map(|o| (file(), o, place(tag)))),
            "/object" => {
                if let Some(id) = id.take() {
                    sheet.objects.insert(id, std::mem::take(&mut now));
                }
            }
            "item" if value(tag, "printable") != Some("0") => sheet.build.extend(number(tag, "objectid").map(|o| (file(), o, place(tag)))),
            _ => {}
        }
    }
    sheet
}

struct Reader<'a, F> {
    zip: &'a mut Zip<F>,
    sheets: HashMap<String, Arc<Sheet>>,
    out: Vec<Triangle>,
    visits: u32,
}

impl<F: Read + Seek> Reader<'_, F> {
    fn sheet(&mut self, name: &str) -> Arc<Sheet> {
        if let Some(s) = self.sheets.get(name) {
            return s.clone();
        }
        let text = self.zip.get_up_to(name, MOST_PART);
        let s = Arc::new(text.map(|b| parse(&String::from_utf8_lossy(&b))).unwrap_or_default());
        self.sheets.insert(name.into(), s.clone());
        s
    }

    fn emit(&mut self, file: &str, id: u32, at: Matrix, depth: u8) {
        self.visits += 1; // kendine bağlanan parçalar sonsuza gitmesin
        if depth > 8 || self.visits > 20_000 || self.out.len() >= MOST_TRIANGLES {
            return;
        }
        let sheet = self.sheet(file);
        let Some(o) = sheet.objects.get(&id) else { return };
        for f in &o.faces {
            let [Some(a), Some(b), Some(c)] = f.map(|i| o.points.get(i as usize).map(|p| apply(&at, *p))) else { continue };
            if self.out.len() >= MOST_TRIANGLES {
                return;
            }
            self.out.push([a, b, c]);
        }
        for (other, part, m) in &o.parts {
            let file = if other.is_empty() { file } else { other };
            self.emit(file, *part, chain(m, &at), depth + 1);
        }
    }
}

fn read<F: Read + Seek>(zip: &mut Zip<F>) -> Vec<Triangle> {
    const MAIN: &str = "3D/3dmodel.model";
    let main = zip.entries.iter().map(|e| &e.name).find(|n| n.eq_ignore_ascii_case(MAIN)).or_else(|| zip.entries.iter().map(|e| &e.name).find(|n| n.ends_with(".model")));
    let Some(main) = main.cloned() else { return vec![] };
    let mut r = Reader { zip, sheets: HashMap::new(), out: vec![], visits: 0 };
    let sheet = r.sheet(&main);
    for (file, id, m) in &sheet.build {
        r.emit(if file.is_empty() { &main } else { file }, *id, *m, 0);
    }
    if r.out.is_empty() {
        for id in sheet.objects.keys() {
            r.emit(&main, *id, SAME, 0);
        }
    }
    r.out
}

// ---- Çizim ----

/// Saydam zemine, önceden çarpılmış BGRA.
pub fn render(mesh: &Mesh, turn: f32, tilt: f32, zoom: f32, w: usize, h: usize) -> Vec<u8> {
    // Büyük modelde üçgenler çekirdeklere bölünür; kareler sonra derinliğe göre birleşir.
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get()).min(8);
    let parts = if mesh.triangles.len() < 200_000 { 1 } else { cores };
    let share = mesh.triangles.len().div_ceil(parts).max(1);
    let draw = |some: &[Triangle]| raster(mesh, some, turn, tilt, zoom, w, h);
    std::thread::scope(|s| {
        let draw = &draw;
        let mut chunks = mesh.triangles.chunks(share);
        let first = chunks.next().unwrap_or_default();
        let others: Vec<_> = chunks.map(|c| s.spawn(move || draw(c))).collect();
        let (mut picture, mut depth) = draw(first);
        for (p, d) in others.into_iter().filter_map(|t| t.join().ok()) {
            for i in 0..depth.len() {
                if d[i] < depth[i] {
                    depth[i] = d[i];
                    picture[i * 4..i * 4 + 4].copy_from_slice(&p[i * 4..i * 4 + 4]);
                }
            }
        }
        picture
    })
}

fn raster(mesh: &Mesh, triangles: &[Triangle], turn: f32, tilt: f32, zoom: f32, w: usize, h: usize) -> (Vec<u8>, Vec<f32>) {
    let mut picture = vec![0u8; w * h * 4];
    let mut depth = vec![f32::MAX; w * h];
    let (st, ct) = turn.sin_cos();
    let (sp, cp) = tilt.sin_cos();
    let k = zoom * w.min(h) as f32 / 2.0 / mesh.radius * 0.95;
    // Ekrandaki yer (x, y) ve uzaklık
    let view = |p: [f32; 3]| {
        let [x, y, z] = std::array::from_fn(|i| p[i] - mesh.center[i]);
        let (x, y) = (x * ct - y * st, x * st + y * ct);
        [w as f32 / 2.0 + x * k, h as f32 / 2.0 - (y * sp + z * cp) * k, (y * cp - z * sp) * k]
    };
    let light = [-0.35f32, -0.55, -0.75]; // sol üstten, önden (ekran ekseni)
    let length = light.iter().map(|v| v * v).sum::<f32>().sqrt();
    for t in triangles {
        let [a, b, c] = t.map(view);
        let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        if area.abs() < 1e-6 {
            continue;
        }
        let x0 = a[0].min(b[0]).min(c[0]).max(0.0) as usize;
        let x1 = (a[0].max(b[0]).max(c[0]).ceil().max(0.0) as usize).min(w);
        let y0 = a[1].min(b[1]).min(c[1]).max(0.0) as usize;
        let y1 = (a[1].max(b[1]).max(c[1]).ceil().max(0.0) as usize).min(h);
        if x0 >= x1 || y0 >= y1 {
            continue;
        }
        let e = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let f = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let mut n = [e[1] * f[2] - e[2] * f[1], e[2] * f[0] - e[0] * f[2], e[0] * f[1] - e[1] * f[0]];
        let long = n.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-9);
        n = n.map(|v| v / long * if n[2] > 0.0 { -1.0 } else { 1.0 }); // hep bize baksın
        let lit = (n.iter().zip(light).map(|(a, b)| a * b).sum::<f32>() / length).max(0.0);
        let shade = 0.28 + 0.72 * lit;
        let color = [235.0, 214.0, 198.0].map(|v: f32| (v * shade) as u8); // B, G, R
        let inv = 1.0 / area;
        for y in y0..y1 {
            let py = y as f32 + 0.5;
            for x in x0..x1 {
                let px = x as f32 + 0.5;
                let u = ((px - a[0]) * (c[1] - a[1]) - (py - a[1]) * (c[0] - a[0])) * inv;
                let v = ((b[0] - a[0]) * (py - a[1]) - (b[1] - a[1]) * (px - a[0])) * inv;
                if u < -0.001 || v < -0.001 || u + v > 1.001 {
                    continue;
                }
                let z = a[2] + u * e[2] + v * f[2];
                let i = y * w + x;
                if z < depth[i] {
                    depth[i] = z;
                    picture[i * 4..i * 4 + 4].copy_from_slice(&[color[0], color[1], color[2], 255]);
                }
            }
        }
    }
    (picture, depth)
}

/// Döndürme ve yakınlaştırma durumu; aynı bakış yeniden çizilmez.
pub struct Viewer {
    pub mesh: Arc<Mesh>,
    turn: f32,
    tilt: f32,
    zoom: f32,
    drawn: std::cell::RefCell<Option<([u32; 5], Bitmap)>>,
}

impl Viewer {
    pub fn new(mesh: Arc<Mesh>) -> Viewer {
        Viewer { mesh, turn: 0.6, tilt: 0.55, zoom: 1.0, drawn: Default::default() }
    }

    pub fn rotate(&mut self, dx: f32, dy: f32) {
        self.turn += dx * 0.011;
        self.tilt = (self.tilt + dy * 0.011).clamp(-1.55, 1.55);
    }

    pub fn wheel(&mut self, notches: f32) {
        self.zoom = (self.zoom * 1.15f32.powf(notches)).clamp(0.4, 8.0);
    }

    pub fn draw(&self, g: &Gfx, r: Rect) {
        let px = |v: f32| (v * g.scale).round().max(1.0) as usize;
        let (w, h) = (px(r.right - r.left), px(r.bottom - r.top));
        let key = [self.turn.to_bits(), self.tilt.to_bits(), self.zoom.to_bits(), w as u32, h as u32];
        let mut drawn = self.drawn.borrow_mut();
        if drawn.as_ref().is_none_or(|d| d.0 != key) {
            let picture = render(&self.mesh, self.turn, self.tilt, self.zoom, w, h);
            *drawn = g.bitmap(&picture, w as u32, h as u32).map(|b| (key, b));
        }
        if let Some((_, b)) = drawn.as_ref() {
            g.image(b, r, 1.0);
        }
    }

    pub fn about(&self) -> String {
        let [x, y, z] = self.mesh.size;
        format!("{x:.0} × {y:.0} × {z:.0} mm, {} üçgen", self.mesh.triangles.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_parts_and_places() {
        let s = parse(
            r#"<model><resources><object id="1"><mesh><vertices><vertex x="0" y="0" z="0"/><vertex x="1" y="0" z="0"/><vertex x="0" y="2" z="0"/></vertices>
            <triangles><triangle v1="0" v2="1" v3="2" paint_color="4"/></triangles></mesh></object>
            <object id="2"><components><component p:path="/3D/Objects/a.model" objectid="1" transform="1 0 0 0 1 0 0 0 1 5 0 0"/></components></object></resources>
            <build><item objectid="2"/><item objectid="1" printable="0"/></build></model>"#,
        );
        assert_eq!(s.objects[&1].faces, [[0, 1, 2]]);
        assert_eq!(s.objects[&2].parts[0].0, "3D/Objects/a.model");
        assert_eq!(s.build.len(), 1);
        assert_eq!(apply(&s.objects[&2].parts[0].2, [1.0, 2.0, 3.0]), [6.0, 2.0, 3.0]);
    }

    #[test]
    fn reads_stl_both_ways() {
        let text = b"solid a\n facet normal 0 0 1\n outer loop\n vertex 0 0 0\n vertex 1 0 0\n vertex 0 2e0 0\n endloop\n endfacet\nendsolid";
        assert_eq!(stl(text), vec![[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 2.0, 0.0]]]);
        let mut binary = vec![0u8; 80];
        binary.extend(1u32.to_le_bytes());
        [0.0f32, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 2.0, 0.0].iter().for_each(|v| binary.extend(v.to_le_bytes()));
        binary.extend([0, 0]);
        assert_eq!(stl(&binary), stl(text));
    }

    #[test]
    fn chain_order() {
        let turn: Matrix = [0.0, 1.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0];
        let mut slide = SAME;
        slide[9] = 10.0;
        assert_eq!(apply(&chain(&turn, &slide), [1.0, 0.0, 0.0]), [10.0, 1.0, 0.0]);
    }
}
