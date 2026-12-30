//! Kısa adres için karekod: 4. sürüm, L düzeyi, en çok 78 harf.
pub const SIZE: usize = 33;
const DATA: usize = 80;
const CHECK: usize = 20;

pub fn code(text: &str) -> Option<[[bool; SIZE]; SIZE]> {
    let b = text.as_bytes();
    if b.len() > 78 {
        return None;
    }
    // 0100, uzunluk, yazı: hepsi yarım bayt kaymış durur
    let mut nibbles = vec![4u8, (b.len() >> 4) as u8, b.len() as u8 & 15];
    nibbles.extend(b.iter().flat_map(|c| [c >> 4, c & 15]));
    nibbles.push(0);
    let mut all: Vec<u8> = nibbles.chunks(2).map(|n| n[0] << 4 | n[1]).collect();
    for fill in [0xEC, 0x11].into_iter().cycle().take(DATA - all.len()) {
        all.push(fill);
    }
    all.extend(check(&all));

    // None: henüz boş, veri girecek
    let mut m = [[None; SIZE]; SIZE];
    let mut eye = |cy: i32, cx: i32| {
        for y in -4..=4i32 {
            for x in -4..=4i32 {
                let (r, c) = (cy + y, cx + x);
                if (0..SIZE as i32).contains(&r) && (0..SIZE as i32).contains(&c) {
                    m[r as usize][c as usize] = Some(![2, 4].contains(&y.abs().max(x.abs())));
                }
            }
        }
    };
    eye(3, 3);
    eye(3, SIZE as i32 - 4);
    eye(SIZE as i32 - 4, 3);
    for y in 0..5 {
        for x in 0..5 {
            let far = (y as i32 - 2).abs().max((x as i32 - 2).abs());
            m[24 + y][24 + x] = Some(far != 1);
        }
    }
    for i in 8..SIZE - 8 {
        m[6][i] = Some(i % 2 == 0);
        m[i][6] = Some(i % 2 == 0);
    }
    // Biçim bilgisi: L düzeyi, 0. maske
    const FORMAT: u32 = 0b111011111000100;
    for i in 0..15 {
        let on = Some(FORMAT >> i & 1 == 1);
        match i {
            0..=5 => m[i][8] = on,
            6..=7 => m[i + 1][8] = on,
            8 => m[8][7] = on,
            _ => m[8][14 - i] = on,
        }
        if i < 8 { m[8][SIZE - 1 - i] = on } else { m[SIZE - 15 + i][8] = on }
    }
    m[SIZE - 8][8] = Some(true);

    let mut bits = all.iter().flat_map(|b| (0..8).rev().map(move |i| b >> i & 1 == 1));
    let mut right = SIZE as i32 - 1;
    let mut up = true;
    while right > 0 {
        if right == 6 {
            right -= 1;
        }
        for step in 0..SIZE {
            let y = if up { SIZE - 1 - step } else { step };
            for x in [right as usize, right as usize - 1] {
                if m[y][x].is_none() {
                    m[y][x] = Some(bits.next().unwrap_or(false) ^ ((x + y) % 2 == 0));
                }
            }
        }
        up = !up;
        right -= 2;
    }
    Some(m.map(|r| r.map(|c| c.unwrap_or(false))))
}

fn times(mut a: u8, mut b: u8) -> u8 {
    let mut r = 0;
    while b > 0 {
        if b & 1 == 1 {
            r ^= a;
        }
        a = a << 1 ^ if a & 0x80 != 0 { 0x1D } else { 0 };
        b >>= 1;
    }
    r
}

/// Reed-Solomon düzeltme baytları.
fn check(data: &[u8]) -> Vec<u8> {
    let mut g = vec![0u8; CHECK];
    g[CHECK - 1] = 1;
    let mut root = 1u8;
    for _ in 0..CHECK {
        for j in 0..CHECK {
            g[j] = times(g[j], root) ^ g.get(j + 1).copied().unwrap_or(0);
        }
        root = times(root, 2);
    }
    let mut rest = vec![0u8; CHECK];
    for b in data {
        let f = b ^ rest.remove(0);
        rest.push(0);
        rest.iter_mut().zip(&g).for_each(|(r, g)| *r ^= times(*g, f));
    }
    rest
}

/// Kenar boşluğuyla birlikte BGRA; her nokta `k` piksel.
pub fn picture(text: &str, k: usize) -> Option<(Vec<u8>, u32, u32)> {
    let m = code(text)?;
    let side = (SIZE + 6) * k;
    let mut p = vec![255u8; side * side * 4];
    for y in 0..side {
        for x in 0..side {
            let at = |v: usize| (v / k).checked_sub(3).filter(|v| *v < SIZE);
            if at(y).zip(at(x)).is_some_and(|(r, c)| m[r][c]) {
                let i = (y * side + x) * 4;
                p[i..i + 3].copy_from_slice(&[0x1F, 0x1C, 0x1B]);
            }
        }
    }
    Some((p, side as u32, side as u32))
}
