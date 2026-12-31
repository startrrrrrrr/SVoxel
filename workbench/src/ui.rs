mod editing;
mod inspection;
mod viewport;

use super::{
    canvas::{Area as R, Canvas},
    render::{self, Image},
    scene::{status, Import, Scene, ZONE},
};
use svoxel::pair::{Pair, Status};
use windows_sys::Win32::Graphics::Gdi::{DT_CENTER as MID, DT_LEFT as LEFT, DT_RIGHT as RIGHT};

const SIDE: i32 = 308;
const HEADER: i32 = 64;
const DARK: u32 = 0x142B3B;
const INK: u32 = 0x1B3447;
const MUTED: u32 = 0x617588;
const STROKE: u32 = 0xDFE7EE;
const PAPER: u32 = 0xFFFFFF;
const ACCENT: u32 = 0x087967;
const MINT: u32 = 0xE1F5EF;
const GRAY: u32 = 0xF2F6F9;
const CUBE: [u32; 3] = [0x85E8CB, 0x36BF9F, 0x07937D];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tool {
    Share,
    CopyInvite,
    Tab(bool),
    Bounds,
    Room,
    Clear,
    Protect,
    Only,
    Locks,
    Paint,
    Erase,
    ImportPatch,
    ImportMod,
    RefreshMods,
    RetryPreview,
    Accept,
    Discard,
    Undo,
    Redo,
    Save,
    Confirm,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Action {
    Tool(Tool),
    Choose(usize),
    Cancel,
    Load,
    Reset,
    Projection(bool),
    Axis(usize),
    Slide,
    Step(i32),
    Single,
    Full,
    Floor(i32),
    Region(usize),
    Zones,
    Page(i32),
}
#[derive(Clone, Copy)]
pub enum Drag {
    Slider,
    Orbit {
        start: (i32, i32),
        last: (i32, i32),
        pan: bool,
        moved: bool,
    },
}

#[derive(Default)]
pub struct App {
    pub session: Option<crate::sync::Session>,
    pub modal: bool,
    pub hwnd: usize,
    pub writing: Option<std::sync::mpsc::Receiver<Result<String, String>>>,
    pub import: Import,
    pub mods: crate::mods::Loader,
    pub editing: bool,
    pub note: String,
    pub scene: Option<Scene>,
    pub image: Image,
    pub dirty: bool,
    pub viewport: R,
    pub targets: Vec<(R, Action)>,
    pub drag: Option<Drag>,
    pub hover: Option<Action>,
    slider: R,
    zone_area: R,
    rows: usize,
}

fn dimensions(pair: &Pair) -> String {
    let [w, h, d] = pair.info.size;
    format!("{w} × {h} × {d}")
}
fn abbreviated(id: &str) -> String {
    if id.chars().count() <= 26 {
        return id.into();
    }
    let mut name = String::new();
    for (i, s) in id.split('@').enumerate() {
        if i > 0 {
            name.push('@');
        }
        if s.chars().count() <= 12 {
            name.push_str(s);
        } else {
            name.extend(s.chars().take(6));
            name.push('…');
            name.extend(s.chars().skip(s.chars().count() - 4));
        }
    }
    name
}
fn pill(c: &Canvas, a: R, s: &str, bg: u32, fg: u32, sz: i32) {
    c.panel(a, 7, bg, bg);
    c.text(a, s, sz, true, fg, MID);
}

impl App {
    pub(crate) fn preview_failed(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|link| link.preview_error.is_some())
    }

    // 资源不全时即使画面仍是已提交稿，也必须保留候选复核入口。
    pub(crate) fn has_candidate(&self) -> bool {
        self.preview_failed() || self.scene.as_ref().is_some_and(|s| s.edit.pending())
    }

    pub fn hit(&self, x: i32, y: i32) -> Option<Action> {
        self.targets.iter().find(|(a, _)| a.has(x, y)).map(|t| t.1)
    }
    pub fn action(&mut self, op: Action) {
        use Action::*;
        match op {
            Cancel => self.import.cancel(),
            Load => {
                if let Some(s) = self.import.load() {
                    self.scene = Some(s);
                    self.session = None;
                    self.editing = false;
                    self.note.clear();
                    self.dirty = true;
                }
            }
            _ => {
                let Some(s) = &mut self.scene else {
                    return;
                };
                self.dirty = true;
                match op {
                    Reset => s.reset(),
                    Projection(p) => s.view.perspective = p,
                    Axis(a) => {
                        s.view.axis = a;
                        s.full();
                    }
                    Step(k) => s.set_cut(s.view.axis, s.view.limit + k),
                    Single => {
                        s.view.single = !s.view.single;
                        s.set_cut(s.view.axis, s.view.limit);
                    }
                    Full => s.full(),
                    Floor(k) => {
                        let n = s.pair.info.levels.len();
                        if n != 0 {
                            s.first_region = 0;
                            s.zone((s.floor as i32 + k).rem_euclid(n as i32) as usize, None);
                        }
                    }
                    Region(j) => s.zone(s.floor, if s.filter == Some(j) { None } else { Some(j) }),
                    Zones => {
                        if s.show_zones {
                            s.full();
                        } else {
                            s.zone(s.floor, None);
                        }
                    }
                    Page(k) => {
                        if let Some(l) = s.pair.info.levels.get(s.floor) {
                            let max = l.regions.len().saturating_sub(self.rows);
                            s.first_region =
                                (s.first_region as i32 + k).clamp(0, max as i32) as usize;
                        }
                        self.dirty = false;
                    }
                    _ => {}
                }
            }
        }
    }
    pub fn down(&mut self, x: i32, y: i32, right: bool) {
        if !right {
            if let Some(a) = self.hit(x, y) {
                if a == Action::Slide {
                    self.drag = Some(Drag::Slider);
                    self.motion(x, y);
                } else {
                    self.action(a);
                }
                return;
            }
        }
        if self.viewport.has(x, y) && self.scene.is_some() {
            self.drag = Some(Drag::Orbit {
                start: (x, y),
                last: (x, y),
                pan: right,
                moved: false,
            });
        }
    }
    pub fn motion(&mut self, x: i32, y: i32) -> bool {
        let old = self.hover;
        self.hover = self.hit(x, y);
        if let (Some(s), Some(d)) = (&mut self.scene, &mut self.drag) {
            match d {
                Drag::Slider => {
                    let a = s.view.axis;
                    let (lo, hi) = s.range(a);
                    let f = ((x - self.slider.0) as f32 / self.slider.2 as f32).clamp(0., 1.);
                    s.set_cut(a, lo + (f * (hi - lo) as f32).round() as i32);
                }
                Drag::Orbit {
                    start,
                    last,
                    pan,
                    moved,
                } => {
                    if !*moved && (x - start.0).abs() + (y - start.1).abs() < 4 {
                        return false;
                    }
                    *moved = true;
                    let dx = (x - last.0) as f32;
                    let dy = (y - last.1) as f32;
                    *last = (x, y);
                    if *pan {
                        s.view.pan[0] += dx;
                        s.view.pan[1] += dy;
                    } else {
                        s.view.yaw -= dx * 0.008;
                        s.view.pitch = (s.view.pitch + dy * 0.008).clamp(-1.56, 1.56);
                    }
                }
            }
            self.dirty = true;
            return true;
        }
        self.hover != old
    }
    pub fn up(&mut self, x: i32, y: i32, shift: bool) {
        if let Some(Drag::Orbit {
            pan: false,
            moved: false,
            ..
        }) = self.drag.take()
        {
            if let Some(s) = &mut self.scene {
                let hit = self.image.hit(x - self.viewport.0, y - self.viewport.1);
                s.pick(hit, shift);
                self.dirty = true;
            }
        }
    }
    pub fn wheel(&mut self, x: i32, y: i32, d: i32) {
        if self.zone_area.has(x, y) {
            self.action(Action::Page(-d.signum()));
        } else if self.viewport.has(x, y) {
            if let Some(s) = &mut self.scene {
                s.view.zoom = (s.view.zoom * 1.13f32.powf(d as f32 / 120.)).clamp(0.16, 18.);
                self.dirty = true;
            }
        }
    }
    pub fn draw(&mut self, c: &Canvas) {
        let (w, h) = (c.w, c.h);
        self.targets.clear();
        c.fill(R(0, 0, w, h), PAPER);
        c.fill(R(0, 0, w, HEADER), DARK);
        c.cube(39, 31, 17, CUBE);
        c.text(R(69, 0, 110, HEADER), "SVoxel", 24, true, PAPER, LEFT);
        c.fill(R(177, 21, 1, 22), 0x476072);
        let menu = R(194, 14, 123, 36);
        self.targets.push((menu, Action::Tool(Tool::Share)));
        let label = match self.session.as_ref() {
            None => "协作工作区  ▾",
            Some(_) => "共享工作区  ▾",
        };
        pill(
            c,
            menu,
            label,
            if self.session.is_none() {
                0x284451
            } else {
                0x086455
            },
            0xE6FFF8,
            14,
        );
        c.fill(R(SIDE - 1, HEADER, 1, h - HEADER), STROKE);
        self.toolbar(c);
        if self.editing && self.scene.is_some() {
            self.zone_area = R::default();
            self.edit_panel(c);
        } else {
            self.sources(c);
            self.levels(c);
        }
        let top = HEADER + 57 + if self.session.is_some() { 38 } else { 0 };
        self.viewport = R(SIDE, top, w - SIDE, h - top - 110);
        let R(x, y, vw, vh) = self.viewport;
        if let Some(s) = &self.scene {
            if self.dirty || self.image.w as i32 != vw || self.image.h as i32 != vh {
                self.image = render::render(s, vw as usize, vh as usize);
                self.dirty = false;
            }
            c.image(x, y, &self.image);
            self.model(c, s);
            self.controls(c);
        } else {
            c.fill(R(SIDE, HEADER, w - SIDE, h - HEADER - 40), 0xEFF4F8);
            let (cx, cy) = ((w + SIDE) / 2, (h + HEADER) / 2 - 68);
            for k in -4..=4 {
                let a = k * 22;
                c.line(
                    (cx + a - 88, cy + 12 + a / 2 + 44),
                    (cx + a + 88, cy + 12 + a / 2 - 44),
                    0xD6E2EC,
                );
                c.line(
                    (cx + a - 88, cy + 12 - a / 2 - 44),
                    (cx + a + 88, cy + 12 - a / 2 + 44),
                    0xD6E2EC,
                );
            }
            for (u, v, col) in [
                (0, -4, [0xDFEBF2, 0xA4BFD2, 0x799CB6]),
                (32, 12, CUBE),
                (-32, 12, [0xD3E2ED, 0x8EADC3, 0x638DA9]),
                (0, 28, CUBE),
                (0, -39, CUBE),
            ] {
                c.cube(cx + u, cy + v, 30, col);
            }
            c.text(
                R(SIDE, cy + 98, w - SIDE, 38),
                "载入一栋建筑",
                24,
                true,
                INK,
                MID,
            );
            c.text(
                R(SIDE, cy + 144, w - SIDE, 26),
                "请从同一份归档的 workbench 文件夹选择投影和功能分区",
                15,
                false,
                MUTED,
                MID,
            );
            c.text(
                R(SIDE, cy + 173, w - SIDE, 26),
                "左上角“协作工作区”可新建空白工作区或打开已有的 state.json",
                14,
                false,
                MUTED,
                MID,
            );
        }
        self.status_bar(c);
    }
}
