//! Hareket: yay, zıplama ve dock büyütmesi.
use std::f32::consts::PI;

/// Sabit süreli animasyon yerine yay: hedef yolda değişse de hız kesilmeden devam eder.
#[derive(Clone, Copy)]
pub struct Spring {
    pub x: f32,
    pub to: f32,
    v: f32,
    stiffness: f32,
    damping: f32,
}

impl Spring {
    /// `bounce`: 0 hiç taşmaz, 1'e yaklaştıkça daha çok sallanır.
    pub fn new(x: f32, stiffness: f32, bounce: f32) -> Spring {
        Spring { x, to: x, v: 0.0, stiffness, damping: 2.0 * stiffness.sqrt() * (1.0 - bounce) }
    }

    pub fn jump(&mut self, x: f32) {
        (self.x, self.to, self.v) = (x, x, 0.0);
    }

    /// Hedefi değiştirmeden iter: oradan yerine süzülerek döner.
    pub fn nudge(&mut self, by: f32) {
        self.x += by;
    }

    pub fn moving(&self) -> bool {
        self.x != self.to || self.v != 0.0
    }

    pub fn step(&mut self, dt: f32) {
        if !self.moving() {
            return;
        }
        // Küçük adımlar: kare hızı düşse bile yay patlamasın.
        let n = (dt / 0.002).ceil().max(1.0);
        let h = dt / n;
        for _ in 0..n as i32 {
            self.v += ((self.to - self.x) * self.stiffness - self.v * self.damping) * h;
            self.x += self.v * h;
        }
        let near = 0.001 * self.to.abs().max(1.0);
        if (self.to - self.x).abs() < near && self.v.abs() < near * 10.0 {
            self.jump(self.to);
        }
    }
}

/// Tıklanan simgenin zıplaması; uygulama açılana kadar sürebilir.
#[derive(Default)]
pub struct Hop {
    pub y: f32, // yukarı doğru
    v: f32,
    pub again: bool,
}

impl Hop {
    const GRAVITY: f32 = 1100.0;
    const SPEED: f32 = 215.0;

    pub fn start(&mut self) {
        self.v = Self::SPEED;
    }

    pub fn moving(&self) -> bool {
        self.y > 0.0 || self.v != 0.0
    }

    pub fn step(&mut self, dt: f32) {
        if !self.moving() {
            return;
        }
        self.v -= Self::GRAVITY * dt;
        self.y += self.v * dt;
        if self.y <= 0.0 {
            self.y = 0.0;
            self.v = if self.again {
                Self::SPEED
            } else if self.v < -80.0 {
                -self.v * 0.42
            } else {
                0.0
            };
        }
    }
}

const REACH: f32 = 130.0;
pub const EXTRA: f32 = 0.62;

/// Dock'un büyüme eğrisi: farenin altındaki simge 1 + EXTRA kat, REACH uzağındakiler normal.
/// Büyüklük eğrisinin toplamı alınarak yer değiştirme bulunur; bu yüzden farenin altındaki
/// nokta hiç kaymaz ve simgeler titremez.
pub fn warp(x: f32, mouse: f32, amount: f32) -> f32 {
    let e = EXTRA * amount;
    let d = x - mouse;
    if d.abs() >= REACH {
        return x + d.signum() * e * REACH / 2.0;
    }
    x + e * (d / 2.0 + REACH / (2.0 * PI) * (PI * d / REACH).sin())
}

/// Dock'un bir yanda en çok ne kadar genişleyebileceği.
pub fn warp_room() -> f32 {
    EXTRA * REACH
}
