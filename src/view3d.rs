//! 3MF ve STL dosyalarını döndürülebilir önizleme penceresinde gösterir.
use crate::gfx::*;
use crate::model::{self, Viewer};
use crate::sys;
use crate::theme::*;
use crate::views::*;
use std::sync::Mutex;

const SIDE: f32 = 620.0;
const HEAD: f32 = 56.0;

static READ: Mutex<Option<(String, Option<std::sync::Arc<model::Mesh>>)>> = Mutex::new(None);

#[derive(Default)]
pub struct Model {
    pub path: String,
    shown: Option<Viewer>,
    failed: bool,
    at: (f32, f32),
    held: bool,
}

impl Model {
    pub fn open(&mut self, path: String, message: u32) {
        *self = Model { path: path.clone(), ..Default::default() };
        std::thread::spawn(move || {
            let mesh = model::load(&path);
            *READ.lock().unwrap() = Some((path, mesh));
            sys::notify(message, 0);
        });
    }

    pub fn receive(&mut self) {
        if let Some((path, mesh)) = READ.lock().unwrap().take().filter(|r| r.0 == self.path) {
            self.failed = mesh.is_none();
            self.shown = mesh.map(Viewer::new);
            self.path = path;
        }
    }

    pub fn close(&mut self) {
        *self = Model::default();
    }
}

impl View for Model {
    fn size(&self) -> (f32, f32) {
        (SIDE, SIDE)
    }
    fn moved(&mut self, x: f32, y: f32) -> bool {
        let (dx, dy) = (x - self.at.0, y - self.at.1);
        self.at = (x, y);
        match &mut self.shown {
            Some(v) if self.held => {
                v.rotate(dx, dy);
                true
            }
            _ => false,
        }
    }
    fn down(&mut self, x: f32, y: f32) -> Option<Act> {
        (self.held, self.at) = (y > HEAD, (x, y));
        None
    }
    fn click(&mut self, _: f32, _: f32) -> Option<Act> {
        self.held = false;
        None
    }
    fn left(&mut self) -> bool {
        self.held = false;
        false
    }
    fn wheel(&mut self, notches: f32) -> bool {
        match &mut self.shown {
            Some(v) => {
                v.wheel(notches);
                true
            }
            None => false,
        }
    }
    fn paint(&mut self, g: &Gfx) {
        let p = pal();
        g.panel(rect(0.0, 0.0, SIDE, SIDE), 20.0);
        let name = self.path.rsplit('/').next().unwrap_or("");
        g.text(name, &g.search, rect(22.0, 6.0, SIDE - 44.0, 24.0), p.text);
        let about = self.shown.as_ref().map_or(String::new(), Viewer::about);
        g.text(&about, &g.label, rect(22.0, 30.0, SIDE - 44.0, 18.0), p.faint);
        let body = rect(14.0, HEAD, SIDE - 28.0, SIDE - HEAD - 34.0);
        g.fill(body, 14.0, p.text.alpha(0.04));
        match &self.shown {
            Some(v) => v.draw(g, body),
            None => g.text(
                if self.failed { "Bu dosyanın modeli okunamadı." } else { "Model okunuyor…" },
                &g.middle,
                body,
                p.faint,
            ),
        }
        g.text("Sürükle döndür    Tekerlek yakınlaştır    Esc kapat", &g.small, rect(14.0, SIDE - 30.0, SIDE - 28.0, 22.0), p.faint);
    }
}
