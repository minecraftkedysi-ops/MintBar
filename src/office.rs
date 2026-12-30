//! Word, PowerPoint ve Excel dosyalarının içeriğini Office açmadan okur. Hiçbir makro ya da bağlantı çalışmaz.
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

const MOST: usize = 24 << 20; // bir parçanın açılmış hali
const PARTS: usize = 400;
const PICTURES: usize = 12;

#[derive(Debug, PartialEq, Clone, Default)]
pub struct Text {
    pub text: String,
    pub size: f32,
    pub bold: bool,
    pub center: bool,
}

#[derive(Debug, PartialEq)]
pub enum Part {
    Text(Text),
    Row(Vec<String>),
    Picture(Vec<u8>), // png, jpeg...
    Gap,              // yeni slayt
}

pub fn read(path: &str, end: &str) -> Option<Vec<Part>> {
    let mut z = Zip::open(File::open(path).ok()?)?;
    let parts = match end {
        "docx" | "docm" => word(&mut z)?,
        "pptx" | "pptm" => slides(&mut z)?,
        _ => table(&mut z)?,
    };
    (!parts.is_empty()).then_some(parts)
}

// ---- Zip ----

pub struct Entry {
    pub name: String,
    packed: usize,
    at: u64,
    method: u16,
}

pub struct Zip<F> {
    file: F,
    pub entries: Vec<Entry>,
}

impl<F: Read + Seek> Zip<F> {
    /// Sondaki içindekiler listesi; dosyaları açmaz.
    pub fn open(mut f: F) -> Option<Zip<F>> {
        let size = f.seek(SeekFrom::End(0)).ok()?;
        let tail = size.min(66_000);
        f.seek(SeekFrom::Start(size - tail)).ok()?;
        let mut b = vec![];
        f.by_ref().take(tail).read_to_end(&mut b).ok()?;
        let end = b.windows(4).rposition(|w| w == b"PK\x05\x06")?;
        let (length, start) = (long(&b, end + 12)?, long(&b, end + 16)?);
        f.seek(SeekFrom::Start(start as u64)).ok()?;
        let mut list = vec![];
        f.by_ref().take((length as u64).min(8 << 20)).read_to_end(&mut list).ok()?;
        let (mut i, mut entries) = (0, vec![]);
        while long(&list, i) == Some(0x0201_4B50) && entries.len() < 20_000 {
            let name = short(&list, i + 28)? as usize;
            let Some(raw) = list.get(i + 46..i + 46 + name) else { break };
            entries.push(Entry {
                name: String::from_utf8_lossy(raw).into(),
                packed: long(&list, i + 20)? as usize,
                at: long(&list, i + 42)? as u64,
                method: short(&list, i + 10)?,
            });
            i += 46 + name + short(&list, i + 30)? as usize + short(&list, i + 32)? as usize;
        }
        Some(Zip { file: f, entries })
    }

    pub fn get(&mut self, name: &str) -> Option<Vec<u8>> {
        self.get_up_to(name, MOST)
    }

    pub fn get_up_to(&mut self, name: &str, most: usize) -> Option<Vec<u8>> {
        let e = self.entries.iter().find(|e| e.name == name)?;
        let (packed, method) = (e.packed.min(most), e.method);
        self.file.seek(SeekFrom::Start(e.at)).ok()?;
        let mut head = [0; 30];
        self.file.read_exact(&mut head).ok()?;
        let skip = short(&head, 26)? as i64 + short(&head, 28)? as i64;
        self.file.seek(SeekFrom::Current(skip)).ok()?;
        let mut b = vec![];
        self.file.by_ref().take(packed as u64).read_to_end(&mut b).ok()?;
        match method {
            0 => Some(b),
            8 => inflate(&b, most),
            _ => None,
        }
    }

    fn text(&mut self, name: &str) -> Option<String> {
        Some(String::from_utf8_lossy(&self.get(name)?).into())
    }
}

fn long(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?))
}

fn short(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?))
}

struct Bits<'a> {
    b: &'a [u8],
    at: usize, // bit
}

impl Bits<'_> {
    fn take(&mut self, n: usize) -> Option<usize> {
        let mut v = 0;
        for i in 0..n {
            v |= ((*self.b.get(self.at >> 3)? >> (self.at & 7) & 1) as usize) << i;
            self.at += 1;
        }
        Some(v)
    }
}

/// Huffman tablosu: uzunluk başına kaç kod var, simgeler sırayla.
struct Codes {
    count: [usize; 16],
    symbols: Vec<usize>,
}

impl Codes {
    fn new(lengths: &[usize]) -> Codes {
        let mut count = [0; 16];
        lengths.iter().for_each(|l| count[*l] += 1);
        count[0] = 0;
        let mut symbols: Vec<usize> = (0..lengths.len()).filter(|s| lengths[*s] > 0).collect();
        symbols.sort_by_key(|s| lengths[*s]);
        Codes { count, symbols }
    }

    fn next(&self, b: &mut Bits) -> Option<usize> {
        let (mut code, mut first, mut index) = (0, 0, 0);
        for n in &self.count[1..] {
            code |= b.take(1)?;
            if code < first + n {
                return self.symbols.get((index + code).checked_sub(first)?).copied();
            }
            index += n;
            first = (first + n) << 1;
            code <<= 1;
        }
        None
    }
}

/// Zip'in sıkıştırmasını açar (RFC 1951).
fn inflate(b: &[u8], most: usize) -> Option<Vec<u8>> {
    const LENGTH: [usize; 29] = [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
    const FAR: [usize; 30] =
        [1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577];
    const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
    let mut b = Bits { b, at: 0 };
    let mut out: Vec<u8> = vec![];
    loop {
        let last = b.take(1)? == 1;
        let (codes, fars) = match b.take(2)? {
            0 => {
                b.at = b.at.div_ceil(8) * 8;
                let n = b.take(16)?;
                b.take(16)?;
                let from = b.at / 8;
                out.extend(b.b.get(from..from + n)?);
                b.at += n * 8;
                if last || out.len() > most {
                    return Some(out);
                }
                continue;
            }
            1 => {
                let l: Vec<usize> = (0..288).map(|n| if n < 144 { 8 } else if n < 256 { 9 } else if n < 280 { 7 } else { 8 }).collect();
                (Codes::new(&l), Codes::new(&[5; 30]))
            }
            2 => {
                let (n, d, c) = (b.take(5)? + 257, b.take(5)? + 1, b.take(4)? + 4);
                let mut l = [0; 19];
                for o in &ORDER[..c] {
                    l[*o] = b.take(3)?;
                }
                let codes = Codes::new(&l);
                let mut l: Vec<usize> = vec![];
                while l.len() < n + d {
                    let (v, times) = match codes.next(&mut b)? {
                        16 => (*l.last()?, 3 + b.take(2)?),
                        17 => (0, 3 + b.take(3)?),
                        18 => (0, 11 + b.take(7)?),
                        v => (v, 1),
                    };
                    l.extend(std::iter::repeat_n(v, times));
                }
                (Codes::new(&l[..n]), Codes::new(&l[n..n + d]))
            }
            _ => return None,
        };
        loop {
            match codes.next(&mut b)? {
                256 => break,
                s if s < 256 => out.push(s as u8),
                s => {
                    let s = s - 257;
                    let extra = if (8..28).contains(&s) { s / 4 - 1 } else { 0 };
                    let n = LENGTH.get(s)? + b.take(extra)?;
                    let s = fars.next(&mut b)?;
                    let far = FAR.get(s)? + b.take((s / 2).saturating_sub(1))?;
                    let from = out.len().checked_sub(far)?;
                    (0..n).for_each(|i| out.push(out[from + i]));
                }
            }
            if out.len() > most {
                return None;
            }
        }
        if last {
            return Some(out);
        }
    }
}

// ---- XML ----

enum Bit<'a> {
    Open(&'a str, &'a str), // ad (öneksiz), özellikler
    Close(&'a str),
    Text(&'a str),
}

struct Xml<'a> {
    s: &'a str,
    close: Option<&'a str>, // <kendini kapatan/>
}

impl<'a> Iterator for Xml<'a> {
    type Item = Bit<'a>;
    fn next(&mut self) -> Option<Bit<'a>> {
        let plain = |n: &'a str| n.rsplit(':').next().unwrap_or(n);
        if let Some(n) = self.close.take() {
            return Some(Bit::Close(n));
        }
        loop {
            let Some(at) = self.s.find('<') else { return None };
            if at > 0 {
                let text = &self.s[..at];
                self.s = &self.s[at..];
                return Some(Bit::Text(text));
            }
            let end = self.s.find('>')?;
            let tag = &self.s[1..end];
            self.s = &self.s[end + 1..];
            if tag.starts_with(['?', '!']) {
                continue;
            }
            if let Some(n) = tag.strip_prefix('/') {
                return Some(Bit::Close(plain(n.trim())));
            }
            let (tag, alone) = tag.strip_suffix('/').map_or((tag, false), |t| (t, true));
            let (name, rest) = tag.split_once(char::is_whitespace).unwrap_or((tag, ""));
            self.close = alone.then(|| plain(name));
            return Some(Bit::Open(plain(name), rest));
        }
    }
}

fn xml(s: &str) -> Xml<'_> {
    Xml { s, close: None }
}

/// `r:embed="..."` gibi; önek yazılmışsa tam aranır.
fn attr<'a>(all: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = all;
    while let Some((n, after)) = rest.split_once('=') {
        let after = after.trim_start();
        let quote = after.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        let (value, next) = after[1..].split_once(quote)?;
        let n = n.trim();
        if n == name || n.rsplit(':').next() == Some(name) {
            return Some(value);
        }
        rest = next;
    }
    None
}

fn plain(s: &str) -> String {
    if !s.contains('&') {
        return s.into();
    }
    let mut out = String::new();
    let mut rest = s;
    while let Some(at) = rest.find('&') {
        out += &rest[..at];
        rest = &rest[at..];
        let Some(end) = rest.find(';').filter(|e| *e < 12) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let name = &rest[1..end];
        let number = |n: &str| if let Some(h) = n.strip_prefix('x') { u32::from_str_radix(h, 16).ok() } else { n.parse().ok() };
        match name {
            "amp" => out.push('&'),
            "lt" => out.push('<'),
            "gt" => out.push('>'),
            "quot" => out.push('"'),
            "apos" => out.push('\''),
            _ => out.extend(name.strip_prefix('#').and_then(number).and_then(char::from_u32)),
        }
        rest = &rest[end + 1..];
    }
    out + rest
}

/// Resim kimliği → zip içindeki yeri.
fn links<F: Read + Seek>(z: &mut Zip<F>, folder: &str, name: &str) -> Vec<(String, String)> {
    let text = z.text(&format!("{folder}/_rels/{name}.rels")).unwrap_or_default();
    let place = |t: &str| match (t.strip_prefix('/'), t.strip_prefix("../")) {
        (Some(t), _) => t.to_string(),
        (_, Some(t)) => format!("{}/{t}", folder.rsplit_once('/').map_or("", |f| f.0)),
        _ => format!("{folder}/{t}"),
    };
    xml(&text)
        .filter_map(|b| match b {
            Bit::Open("Relationship", a) if attr(a, "TargetMode") != Some("External") => Some((attr(a, "Id")?.into(), place(attr(a, "Target")?))),
            _ => None,
        })
        .collect()
}

/// Word ve slayt paragrafları aynı biçimde gezilir.
fn walk<F: Read + Seek>(z: &mut Zip<F>, text: &str, links: &[(String, String)], normal: f32, out: &mut Vec<Part>) {
    let mut now = Text { size: normal, ..Default::default() };
    let (mut writing, mut sized, mut bullet, mut skip, mut title) = (false, false, false, 0, false);
    let mut cells: Vec<String> = vec![];
    let mut tables = 0;
    let mut pictures = out.iter().filter(|p| matches!(p, Part::Picture(_))).count();
    for bit in xml(text) {
        if out.len() >= PARTS {
            return;
        }
        match bit {
            Bit::Open("Fallback", _) => skip += 1, // aynı içeriğin eski sürümler için kopyası
            Bit::Close("Fallback") => skip -= 1,
            _ if skip > 0 => {}
            Bit::Open("sp", _) => title = false,
            Bit::Open("ph", a) => title = matches!(attr(a, "type"), Some("title" | "ctrTitle")),
            Bit::Open("p", _) => {
                now = Text { size: if title { normal * 1.7 } else { normal }, bold: title, ..Default::default() };
                (sized, bullet) = (title, false);
            }
            Bit::Open("pStyle", a) => {
                // Türkçe Word: Balk1, KonuBal
                let style = attr(a, "val").unwrap_or("").to_lowercase();
                let level = style.chars().last().and_then(|c| c.to_digit(10)).unwrap_or(1);
                if style == "title" || style.starts_with("konuba") {
                    (now.size, now.bold, sized) = (normal * 1.8, true, true);
                } else if style.starts_with("heading") || style.starts_with("balk") {
                    (now.size, now.bold, sized) = (normal * [1.55, 1.3, 1.15][level.clamp(1, 3) as usize - 1], true, true);
                }
            }
            Bit::Open("numPr" | "buChar" | "buAutoNum", _) => bullet = true,
            Bit::Open("jc", a) => now.center = attr(a, "val") == Some("center"),
            Bit::Open("pPr", a) if attr(a, "algn") == Some("ctr") => now.center = true,
            Bit::Open("sz", a) if !sized && now.text.is_empty() => {
                if let Some(half) = attr(a, "val").and_then(|v| v.parse::<f32>().ok()) {
                    now.size = (half / 22.0 * normal).clamp(normal * 0.75, normal * 2.4);
                }
            }
            Bit::Open("b", a) if now.text.is_empty() => now.bold = !matches!(attr(a, "val"), Some("0" | "false")),
            Bit::Open("rPr", a) if now.text.is_empty() && attr(a, "b") == Some("1") => now.bold = true,
            Bit::Open("t", _) => writing = true,
            Bit::Close("t") => writing = false,
            Bit::Text(t) if writing => {
                if now.text.is_empty() && bullet {
                    now.text = "•  ".into();
                }
                now.text += &plain(t);
            }
            Bit::Open("tab", _) if !now.text.is_empty() => now.text += "    ",
            Bit::Open("br", a) if !now.text.is_empty() && attr(a, "type").is_none() => now.text.push('\n'),
            Bit::Open("tbl", _) => tables += 1,
            Bit::Close("tbl") => tables -= 1,
            Bit::Open("tr", _) if tables == 1 => cells.clear(),
            Bit::Open("tc", _) if tables == 1 => cells.push(String::new()),
            Bit::Close("tr") if tables == 1 => out.push(Part::Row(std::mem::take(&mut cells))),
            Bit::Close("p") => {
                let done = std::mem::take(&mut now);
                match cells.last_mut().filter(|_| tables > 0) {
                    Some(c) => {
                        if !c.is_empty() {
                            c.push('\n');
                        }
                        *c += done.text.trim();
                    }
                    None if !done.text.trim().is_empty() => out.push(Part::Text(done)),
                    None => {}
                }
            }
            Bit::Open("blip", a) if pictures < PICTURES => {
                let place = attr(a, "embed").and_then(|id| links.iter().find(|l| l.0 == id));
                if let Some(b) = place.and_then(|l| z.get(&l.1)) {
                    out.push(Part::Picture(b));
                    pictures += 1;
                }
            }
            _ => {}
        }
    }
}

fn word<F: Read + Seek>(z: &mut Zip<F>) -> Option<Vec<Part>> {
    let text = z.text("word/document.xml")?;
    let links = links(z, "word", "document.xml");
    let mut out = vec![];
    walk(z, &text, &links, 15.0, &mut out);
    Some(out)
}

fn slides<F: Read + Seek>(z: &mut Zip<F>) -> Option<Vec<Part>> {
    let number = |n: &str| n.strip_prefix("ppt/slides/slide")?.strip_suffix(".xml")?.parse::<u32>().ok();
    let mut all: Vec<u32> = z.entries.iter().filter_map(|e| number(&e.name)).collect();
    all.sort();
    let mut out = vec![];
    for (i, n) in all.iter().enumerate() {
        if i > 0 {
            out.push(Part::Gap);
        }
        let name = format!("slide{n}.xml");
        let text = z.text(&format!("ppt/slides/{name}"))?;
        let links = links(z, "ppt/slides", &name);
        walk(z, &text, &links, 16.0, &mut out);
    }
    Some(out)
}

/// İlk sayfa.
fn table<F: Read + Seek>(z: &mut Zip<F>) -> Option<Vec<Part>> {
    let mut shared: Vec<String> = vec![];
    let mut on = false;
    for bit in xml(&z.text("xl/sharedStrings.xml").unwrap_or_default()) {
        match bit {
            Bit::Open("si", _) => shared.push(String::new()),
            Bit::Open("t", _) => on = true,
            Bit::Close("t") => on = false,
            Bit::Text(t) if on => *shared.last_mut()? += &plain(t),
            _ => {}
        }
    }
    let name = z.entries.iter().map(|e| e.name.clone()).filter(|n| n.starts_with("xl/worksheets/sheet")).min_by_key(|n| (n.len(), n.clone()))?;
    let (mut out, mut row, mut column, mut kind) = (vec![], vec![], 0, String::new());
    for bit in xml(&z.text(&name)?) {
        match bit {
            Bit::Open("row", _) => row = vec![],
            Bit::Close("row") if !row.is_empty() => out.push(Part::Row(std::mem::take(&mut row))),
            Bit::Open("c", a) => {
                let letters = attr(a, "r").unwrap_or("").bytes().take_while(u8::is_ascii_uppercase);
                let n = letters.take(3).fold(0, |n, b| n * 26 + (b - b'A') as usize + 1);
                column = if n > 0 { n - 1 } else { row.len() };
                kind = attr(a, "t").unwrap_or("").into();
            }
            Bit::Open("v" | "t", _) => on = true,
            Bit::Close("v" | "t") => on = false,
            Bit::Text(t) if on && column < 12 => {
                row.resize(row.len().max(column + 1), String::new());
                row[column] += &match kind.as_str() {
                    "s" => t.parse::<usize>().ok().and_then(|n| shared.get(n)).cloned().unwrap_or_default(),
                    _ => plain(t),
                };
            }
            _ => {}
        }
        if out.len() >= PARTS {
            break;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn deflate() {
        // Python: zlib.compressobj(9, DEFLATED, -15) çıktıları
        let fixed = [0x2B, 0x4E, 0xCC, 0x2D, 0xC8, 0x49, 0x55, 0x28, 0x46, 0xA6, 0x00];
        assert_eq!(inflate(&fixed, 100).unwrap(), b"sample sample sample");
        assert_eq!(inflate(&[1, 2, 0, 0xFD, 0xFF, b'a', b'b'], 100).unwrap(), b"ab");
        assert!(inflate(&fixed[..5], 100).is_none());
        assert!(inflate(&[], 100).is_none());
        for n in 0..=255u8 {
            let _ = inflate(&[n, n.wrapping_mul(37), 255 - n, n, 7, n], 1000); // çöp veri çökertmesin
        }
    }

    #[test]
    fn paragraphs() {
        let x = r#"<w:p><w:pPr><w:pStyle w:val="Balk1"/></w:pPr><w:r><w:t>Baş &amp; son</w:t></w:r></w:p>
            <w:p><w:pPr><w:numPr/><w:jc w:val='center'/></w:pPr><w:r><w:rPr><w:b/></w:rPr><w:t>bir</w:t></w:r></w:p><w:p/>
            <w:tbl><w:tr><w:tc><w:p><w:r><w:t>a</w:t></w:r></w:p></w:tc><w:tc><w:p/></w:tc></w:tr></w:tbl>"#;
        let mut z = Zip { file: Cursor::new(vec![]), entries: vec![] };
        let mut out = vec![];
        walk(&mut z, x, &[], 10.0, &mut out);
        assert_eq!(out[0], Part::Text(Text { text: "Baş & son".into(), size: 15.5, bold: true, center: false }));
        assert_eq!(out[1], Part::Text(Text { text: "•  bir".into(), size: 10.0, bold: true, center: true }));
        assert_eq!(out[2], Part::Row(vec!["a".into(), "".into()]));
        assert_eq!(out.len(), 3);
        assert_eq!(plain("&#x131;&#65;&yok;&"), "ıA&");
        for cut in 0..x.len() {
            if let Some(part) = x.get(..cut) {
                walk(&mut z, part, &[], 10.0, &mut vec![]); // yarım dosya
            }
        }
    }

    #[test]
    fn zip_names() {
        let mut b = vec![0u8; 10];
        let start = b.len() as u32;
        for name in ["a/", "a/b.txt"] {
            let mut head = [0u8; 46];
            head[..4].copy_from_slice(b"PK\x01\x02");
            head[28] = name.len() as u8;
            b.extend(head);
            b.extend(name.as_bytes());
        }
        let length = b.len() as u32 - start;
        let mut end = [0u8; 22];
        end[..4].copy_from_slice(b"PK\x05\x06");
        end[12..16].copy_from_slice(&length.to_le_bytes());
        end[16..20].copy_from_slice(&start.to_le_bytes());
        b.extend(end);
        let names = |b: Vec<u8>| Zip::open(Cursor::new(b)).map(|z| z.entries.into_iter().map(|e| e.name).collect::<Vec<_>>());
        assert_eq!(names(b.clone()).unwrap(), ["a/", "a/b.txt"]);
        assert!(names(b[..40].to_vec()).is_none());
        assert!(names(vec![]).is_none());
    }
}
