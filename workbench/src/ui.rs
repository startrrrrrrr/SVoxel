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
    fn sources(&mut self, c: &Canvas) {
        c.text(R(22, 80, 180, 31), "导入文件", 18, true, INK, LEFT);
        let slots = &self.import.paths;
        if slots.iter().any(Option::is_some) {
            let a = R(236, 82, 54, 30);
            self.targets.push((a, Action::Cancel));
            c.text(a, "清空", 14, false, ACCENT, RIGHT);
        }
        for (i, slot) in slots.iter().enumerate() {
            let y = 123 + 78 * i as i32;
            let action = Action::Choose(i);
            let a = R(20, y, SIDE - 40, 66);
            self.targets.push((a, action));
            let active = self.hover == Some(action);
            c.panel(
                a,
                9,
                if active { 0xF2FBF9 } else { PAPER },
                if active { ACCENT } else { 0xCEDBE5 },
            );
            c.panel(
                R(31, y + 14, 38, 38),
                8,
                if i == 0 { MINT } else { 0xEAF1FF },
                if i == 0 { MINT } else { 0xEAF1FF },
            );
            if i == 0 {
                c.cube(50, y + 33, 11, [0x47BFA5, 0x198F7C, 0x126B63]);
            } else {
                for (u, v, t) in [
                    (0, 0, 0x506FB2),
                    (10, 0, 0x7C9DDB),
                    (0, 10, 0x7C9DDB),
                    (10, 10, 0x506FB2),
                ] {
                    c.panel(R(41 + u, y + 24 + v, 8, 8), 2, t, t);
                }
            }
            let (title, file) = if i == 0 {
                ("导入建筑 .schem", "选择建筑投影")
            } else {
                ("导入功能分区", "选择 .regions.json")
            };
            let f = slot
                .as_deref()
                .and_then(|p| p.file_name())
                .map(|s| s.to_string_lossy());
            c.text(R(81, y + 8, 175, 26), title, 15, true, INK, LEFT);
            c.text(
                R(81, y + 33, 175, 23),
                f.as_deref().unwrap_or(file),
                13,
                false,
                if f.is_some() { ACCENT } else { MUTED },
                LEFT,
            );
            c.text(R(256, y + 17, 24, 29), "›", 22, false, MUTED, MID);
        }
        let mut ok = false;
        let (first, second, color) = match &self.import.result {
            Some(Ok(p)) => {
                ok = true;
                (
                    format!("同稿  {}", abbreviated(&p.info.pair_id)),
                    format!(
                        "{}   ·   {}   ·   {}",
                        status(p.info.status),
                        dimensions(p),
                        if p.opening_warning.is_some() {
                            "洞口需复核"
                        } else if p.enhanced {
                            "双向核对"
                        } else {
                            "旧版配对"
                        }
                    ),
                    ACCENT,
                )
            }
            Some(Err(reason)) => ("核对未通过".into(), reason.to_string(), 0xB64837),
            None => match slots {
                [None, None] if self.scene.is_some() => (
                    "当前建筑已载入".into(),
                    "选择另一对文件即可切换建筑".into(),
                    ACCENT,
                ),
                [None, None] => (
                    "等待选择文件".into(),
                    "当前视图会保留到下一次载入".into(),
                    MUTED,
                ),
                [Some(_), None] => (
                    "还需要功能分区".into(),
                    "请选择同一稿的 .regions.json".into(),
                    MUTED,
                ),
                [None, Some(_)] => (
                    "还需要建筑投影".into(),
                    "请选择同一稿的 .schem".into(),
                    MUTED,
                ),
                _ => (
                    "正在核对文件…".into(),
                    "核对稿号、摘要和空间坐标".into(),
                    ACCENT,
                ),
            },
        };
        c.text(R(23, 278, 263, 23), &first, 14, true, color, LEFT);
        c.text(R(23, 302, 263, 22), &second, 13, false, color, LEFT);
        let a = R(20, 337, SIDE - 40, 44);
        if ok {
            self.targets.push((a, Action::Load));
        }
        pill(
            c,
            a,
            "载入这一对",
            if ok {
                if self.hover == Some(Action::Load) {
                    0x086455
                } else {
                    ACCENT
                }
            } else {
                0xE7EDF2
            },
            if ok { PAPER } else { 0x8295A4 },
            16,
        );
        c.fill(R(0, 402, SIDE, 1), STROKE);
    }
    fn levels(&mut self, c: &Canvas) {
        self.zone_area = R(0, 404, SIDE, c.h - 444);
        c.text(R(22, 416, 164, 34), "功能分区", 18, true, INK, LEFT);
        let Some(s) = &mut self.scene else {
            c.text(
                R(22, 455, 265, 28),
                "载入后可查看楼层与用途",
                14,
                false,
                MUTED,
                LEFT,
            );
            return;
        };
        let state = s.pair.info.status;
        let (bg, fg) = match state {
            Status::Ready => (MINT, ACCENT),
            Status::Unassigned => (GRAY, MUTED),
            Status::NeedsReview => (0xFFF0D6, 0x96601C),
        };
        if state == Status::NeedsReview && !s.edit.pending() {
            let a = R(155, 418, 132, 28);
            self.targets.push((a, Action::Tool(Tool::Confirm)));
            pill(c, a, "待复核 · 确认分区", bg, fg, 13);
        } else {
            pill(c, R(218, 418, 69, 28), status(state), bg, fg, 13);
        }
        let ls = &s.pair.info.levels;
        let Some(l) = ls.get(s.floor) else {
            c.text(
                R(22, 457, 264, 28),
                "这栋建筑没有提供房间用途。",
                14,
                false,
                MUTED,
                LEFT,
            );
            c.text(
                R(22, 484, 264, 28),
                "点选一格后按住 Shift 再点另一格",
                14,
                false,
                MUTED,
                LEFT,
            );
            c.text(
                R(22, 509, 264, 28),
                "可以查看两点之间的框选范围。",
                14,
                false,
                MUTED,
                LEFT,
            );
            return;
        };
        let a = R(20, 462, 268, 38);
        c.panel(a, 7, GRAY, STROKE);
        c.text(
            R(61, 462, 186, 38),
            &format!("{}    Y = {}", l.id, l.y),
            14,
            true,
            INK,
            MID,
        );
        if ls.len() > 1 {
            for (x, k, t) in [(20, -1, "‹"), (248, 1, "›")] {
                let a = R(x, 462, 40, 38);
                self.targets.push((a, Action::Floor(k)));
                c.text(a, t, 22, true, ACCENT, MID);
            }
        }
        self.rows = ((c.h - 593) / 34).max(1) as usize;
        let max = l.regions.len().saturating_sub(self.rows);
        s.first_region = s.first_region.min(max);
        let a = R(22, 506, 118, 31);
        self.targets.push((a, Action::Zones));
        c.text(
            a,
            if s.show_zones {
                "关闭分区着色"
            } else {
                "按分区查看"
            },
            14,
            true,
            ACCENT,
            LEFT,
        );
        if max > 0 {
            for (x, d, sign) in [(207, -1, "↑"), (246, 1, "↓")] {
                let a = R(x, 505, 38, 32);
                self.targets.push((a, Action::Page(d)));
                c.text(a, sign, 16, true, ACCENT, MID);
            }
        } else {
            c.text(
                R(172, 504, 113, 34),
                &format!("共 {} 个区域", l.regions.len()),
                13,
                false,
                MUTED,
                RIGHT,
            );
        }
        for (k, (i, r)) in l
            .regions
            .iter()
            .enumerate()
            .skip(s.first_region)
            .take(self.rows)
            .enumerate()
        {
            let y = 541 + k as i32 * 34;
            let a = R(20, y, 268, 32);
            let action = Action::Region(i);
            self.targets.push((a, action));
            if s.filter == Some(i) || self.hover == Some(action) {
                c.panel(a, 5, GRAY, GRAY);
            }
            c.panel(
                R(26, y + 10, 12, 12),
                3,
                ZONE[i % ZONE.len()],
                ZONE[i % ZONE.len()],
            );
            c.text(R(49, y, 161, 32), &r.function, 14, false, INK, LEFT);
            c.text(
                R(205, y, 76, 32),
                &format!("{} 格", r.cells.len()),
                13,
                false,
                MUTED,
                RIGHT,
            );
        }
    }
    fn collaboration_status(&self, c: &Canvas, link: &crate::sync::Session, y: i32, w: i32) {
        let v = &link.monitor.view;
        let (bg, fg) = match v.connection {
            "已连接" => (MINT, ACCENT),
            "已断开" => (0xFDEBE6, 0xAD3927),
            "单次已验证" => (0xE8F2FF, 0x235A9B),
            _ => (GRAY, MUTED),
        };
        let x = SIDE + 20;
        pill(c, R(x, y, 103, 31), v.connection, bg, fg, 14);
        let busy = v.activity != "空闲";
        c.text(
            R(x + 119, y, 58, 31),
            v.activity,
            14,
            true,
            if busy { ACCENT } else { INK },
            LEFT,
        );
        c.text(R(x + 179, y, w - 465, 31), &v.last, 13, false, MUTED, LEFT);
        let right = SIDE + w;
        let granted = link.ws.book.grant.is_some();
        pill(
            c,
            R(right - 253, y, 103, 31),
            if granted {
                "区域已授权"
            } else {
                "仅预览"
            },
            if granted { 0xEAE9FF } else { GRAY },
            if granted { 0x5945A3 } else { INK },
            13,
        );
        if link.ws.head.candidate_id.is_some() {
            let count = link.ws.book.counts.unwrap_or_default().total();
            pill(
                c,
                R(right - 140, y, 120, 31),
                &format!("{count} 格待复核"),
                0xFFF1D3,
                0x8B5200,
                13,
            );
        } else {
            pill(c, R(right - 140, y, 120, 31), "无候选", GRAY, MUTED, 13);
        }
    }
    fn model(&self, c: &Canvas, s: &Scene) {
        let p = &s.pair;
        let R(x, y, w, h) = self.viewport;
        c.text(
            R(x + 23, HEADER, w - 316, 57),
            &self.session.as_ref().map_or_else(
                || p.info.pair_id.clone(),
                |l| {
                    format!(
                        "{}   ·   r{}   /   #{}   ·   最近编辑 {}",
                        abbreviated(&l.ws.head.source_pair),
                        l.ws.head.rev,
                        l.ws.head.seq,
                        if l.ws.head.last_actor == "ai" {
                            "AI"
                        } else {
                            "人工"
                        }
                    )
                },
            ),
            if p.info.pair_id.len() > 26 { 14 } else { 17 },
            true,
            INK,
            LEFT,
        );
        if let Some(link) = self.session.as_ref() {
            self.collaboration_status(c, link, y - 42, w);
        }
        c.fill(R(x, y - 1, w, 1), STROKE);
        let [a, b, d] = p.info.schematic_offset;
        let label = format!(
            "{}   ·   {} 格   ·   原点 ({a}, {b}, {d})",
            dimensions(p),
            p.non_air
        );
        let size = (label.chars().count() as i32 * 7 + 30).min(w - 32);
        c.panel(R(x + 16, y + 14, size, 32), 7, 0xFFFFFF, 0xD8E2E9);
        c.text(
            R(x + 28, y + 14, size - 20, 32),
            &label,
            13,
            false,
            INK,
            LEFT,
        );
        if s.show_zones {
            let l = &p.info.levels[s.floor];
            let name = s
                .filter
                .map(|j| format!("{} · {}", l.regions[j].room, l.regions[j].function))
                .unwrap_or_else(|| "功能分区".into());
            c.text(
                R(x + 24, y + 50, w - 40, 27),
                &format!("{}  /  {}", l.id, name),
                14,
                true,
                ACCENT,
                LEFT,
            );
        }
        let (cx, cy) = (x + 58, y + h - 56);
        c.panel(R(cx - 44, cy - 44, 88, 88), 44, 0xF5F9FC, 0xD8E2E9);
        for (i, (letter, col)) in [("X", 0xCF5550), ("Y", 0x158666), ("Z", 0x3A72CB)]
            .into_iter()
            .enumerate()
        {
            let [u, v] = self.image.axes[i];
            let end = (cx + (23. * u) as i32, cy + (23. * v) as i32);
            c.line((cx, cy), end, col);
            c.line((cx + 1, cy), (end.0 + 1, end.1), col);
            c.text(
                R(cx + (32. * u) as i32 - 9, cy + (32. * v) as i32 - 9, 18, 18),
                letter,
                12,
                true,
                col,
                MID,
            );
        }
        c.text(
            R(x + 118, y + h - 39, w - 138, 29),
            "左键旋转    右键平移    滚轮缩放    单击拾取",
            13,
            false,
            0x486071,
            RIGHT,
        );
    }
    fn controls(&mut self, c: &Canvas) {
        use Action::*;
        let s = self.scene.as_ref().unwrap();
        let v = s.view;
        let y = c.h - 110;
        let mut button = |a: R, tag: Action, txt: &str, on: bool| {
            let bg = if on {
                MINT
            } else if self.hover == Some(tag) {
                GRAY
            } else {
                PAPER
            };
            c.panel(a, 6, bg, if on { 0xA7DACC } else { STROKE });
            c.text(a, txt, 14, on, if on { ACCENT } else { INK }, MID);
            self.targets.push((a, tag));
        };
        button(
            R(c.w - 264, 76, 70, 33),
            Projection(false),
            "正交",
            !v.perspective,
        );
        button(
            R(c.w - 190, 76, 70, 33),
            Projection(true),
            "透视",
            v.perspective,
        );
        button(R(c.w - 106, 76, 86, 33), Reset, "复位", false);
        c.fill(R(SIDE, y, c.w - SIDE, 1), STROKE);
        for (i, t) in ["X", "Y", "Z"].iter().enumerate() {
            button(
                R(SIDE + 18 + i as i32 * 40, y + 18, 36, 34),
                Axis(i),
                t,
                i == v.axis,
            );
        }
        let (lo, hi) = s.range(v.axis);
        let text = format!(
            "{} {} {}",
            ["X", "Y", "Z"][v.axis],
            if v.single { "=" } else { "≤" },
            v.limit
        );
        c.text(R(SIDE + 141, y + 15, 114, 40), &text, 14, true, INK, MID);
        button(R(SIDE + 260, y + 19, 32, 32), Step(-1), "−", false);
        button(R(c.w - 226, y + 19, 32, 32), Step(1), "+", false);
        button(R(c.w - 176, y + 18, 80, 34), Single, "仅此层", v.single);
        button(R(c.w - 87, y + 18, 67, 34), Full, "全景", false);
        let x = SIDE + 310;
        let width = (c.w - 244 - x).max(20);
        let pos = x + width * (v.limit - lo) / (hi - lo).max(1);
        self.slider = R(x, y + 14, width, 42);
        self.targets.push((R(x - 8, y + 14, width + 16, 42), Slide));
        c.fill(R(x, y + 33, width, 4), STROKE);
        c.fill(R(x, y + 33, pos - x, 4), ACCENT);
        c.panel(R(pos - 8, y + 27, 16, 16), 8, ACCENT, ACCENT);
    }
    fn status_bar(&mut self, c: &Canvas) {
        let y = c.h - 40;
        c.fill(R(0, y, c.w, 40), 0xF6F9FB);
        c.fill(R(0, y, c.w, 1), STROKE);
        let x = c.w - 323;
        let label = if self.mods.warning {
            "刷新 · 警告".to_owned()
        } else {
            format!("刷新 · {} 包", self.mods.jars)
        };
        for (rect, tool, text) in [
            (R(x, y + 5, 100, 30), Tool::ImportMod, "导入 MOD"),
            (
                R(x + 106, y + 5, 108, 30),
                Tool::RefreshMods,
                label.as_str(),
            ),
        ] {
            let active = !self.mods.busy && self.writing.is_none();
            let action = Action::Tool(tool);
            if active {
                self.targets.push((rect, action));
            }
            let warning = tool == Tool::RefreshMods && self.mods.warning;
            let (bg, fg) = if !active {
                (GRAY, MUTED)
            } else if self.hover == Some(action) {
                (ACCENT, PAPER)
            } else if warning {
                (0xFFF1D3, 0x8B5200)
            } else if tool == Tool::ImportMod {
                (MINT, ACCENT)
            } else {
                (0xE6EDF2, INK)
            };
            pill(c, rect, text, bg, fg, 13);
        }
        let message = if self.mods.busy {
            Some("正在读取模组资源…")
        } else {
            self.mods.message.as_ref().map(|(m, _)| m.as_str())
        };
        let Some(s) = &self.scene else {
            c.text(
                R(22, y, x - 40, 40),
                message.unwrap_or("尚未载入  ·  工作台不会写入原文件"),
                13,
                false,
                MUTED,
                LEFT,
            );
            return;
        };
        c.text(
            R(22, y, SIDE - 28, 40),
            if self.writing.is_some() {
                "正在保存，仍可查看模型"
            } else if let Some(error) = self
                .session
                .as_ref()
                .and_then(|l| l.preview_error.as_deref())
            {
                error
            } else if s.edit.pending() {
                "候选预览 · 尚未保留"
            } else if s.pair.opening_warning.is_some()
                && s.pair.info.status == svoxel::pair::Status::NeedsReview
            {
                "旧稿洞口已重算，请复核后另存"
            } else if !self.note.is_empty() {
                &self.note
            } else if s.pair.enhanced {
                "已核对投影与分区摘要"
            } else {
                "旧版配对 · 未绑定分区内容摘要"
            },
            13,
            false,
            if !s.edit.pending() && (!self.note.is_empty() || s.pair.enhanced) {
                ACCENT
            } else {
                0x916421
            },
            LEFT,
        );
        let msg = if let Some(a) = s.edit.area.as_ref().filter(|a| a.count() == 1) {
            let cell = a.bounds.min;
            format!(
                "X {}    Y {}    Z {}      {}",
                cell[0],
                cell[1],
                cell[2],
                s.pair.at(cell).unwrap_or(crate::editor::AIR)
            )
        } else if let Some(area) = &s.edit.area {
            let (lo, hi) = (area.bounds.min, area.bounds.max);
            if area.tiles.is_some() {
                format!(
                    "分区轮廓  {} 格    外接范围  {lo:?}  →  {hi:?}",
                    area.count()
                )
            } else {
                format!(
                    "范围  {lo:?}  →  {hi:?}      {} × {} × {} 格",
                    hi[0] - lo[0] + 1,
                    hi[1] - lo[1] + 1,
                    hi[2] - lo[2] + 1
                )
            }
        } else {
            "点选方块查看坐标与状态    ·    Shift + 单击第二格框选".into()
        };
        c.text(
            R(SIDE + 20, y, x - SIDE - 30, 40),
            message.unwrap_or(&msg),
            13,
            false,
            INK,
            LEFT,
        );
        c.text(
            R(c.w - 96, y, 75, 40),
            &format!("{:.0}%", s.view.zoom * 100.),
            13,
            true,
            MUTED,
            RIGHT,
        );
    }
}

impl App {
    fn toolbar(&mut self, c: &Canvas) {
        use Tool::*;
        let w = c.w;
        let Some(s) = &self.scene else {
            c.text(
                R(w - 306, 0, 280, HEADER),
                concat!("v", env!("CARGO_PKG_VERSION"), "    /    3D 工作台"),
                14,
                true,
                0xA9DAD0,
                RIGHT,
            );
            return;
        };
        let edit = &s.edit;
        let pending = edit.pending()
            || self
                .session
                .as_ref()
                .is_some_and(|l| l.preview_error.is_some());
        let (back, next) = self.session.as_ref().map_or_else(
            || edit.depths(),
            |l| (l.ws.book.undo.len(), l.ws.book.redo.len()),
        );
        let fmt = |name: &str, n: usize| {
            if n == 0 {
                name.to_owned()
            } else {
                format!("{name} {n}")
            }
        };
        let mut top = |r: R, t: Tool, label: &str, on: bool, enabled: bool| {
            let bg = if !enabled {
                DARK
            } else if on {
                0x2E5463
            } else if t == CopyInvite {
                if self.hover == Some(Action::Tool(t)) {
                    0x087C76
                } else {
                    0x12605F
                }
            } else if self.hover == Some(Action::Tool(t)) {
                0x285164
            } else {
                DARK
            };
            if enabled {
                self.targets.push((r, Action::Tool(t)));
            }
            pill(
                c,
                r,
                label,
                bg,
                if !enabled {
                    0x77909F
                } else if on {
                    0x90F5D7
                } else {
                    0xE3EFF4
                },
                14,
            );
        };
        let narrow = w < 1030;
        top(
            if narrow {
                R(320, 14, 112, 36)
            } else {
                R(338, 14, 114, 36)
            },
            Tab(false),
            "文件与分区",
            !self.editing,
            true,
        );
        top(
            if narrow {
                R(436, 14, 90, 36)
            } else {
                R(458, 14, 98, 36)
            },
            Tab(true),
            "局部编辑",
            self.editing,
            true,
        );
        let copied = self
            .session
            .as_ref()
            .is_some_and(|s| s.copied_until.is_some());
        let x = if narrow { 532 } else { 566 };
        let invite = R(x, 14, (w - 316 - x).clamp(128, 148), 36);
        top(
            invite,
            CopyInvite,
            if copied {
                "已复制指令"
            } else {
                "复制 AI 接入指令"
            },
            copied,
            self.session.is_some() || !pending,
        );
        if w >= 1120 {
            let title = if pending {
                "待复核"
            } else if self.session.is_some() {
                "已共享"
            } else if edit.unsaved() {
                "未另存"
            } else {
                "工作稿"
            };
            c.text(
                R(718, 0, w - 1034, HEADER),
                &format!("{title}  r{}", edit.revision),
                13,
                false,
                if pending { 0xFFD18D } else { 0xB9DBE5 },
                MID,
            );
        }
        top(
            R(w - 308, 14, 79, 36),
            Undo,
            &fmt("撤销", back),
            false,
            !pending && back > 0,
        );
        top(
            R(w - 224, 14, 79, 36),
            Redo,
            &fmt("重做", next),
            false,
            !pending && next > 0,
        );
        let a = R(w - 131, 13, 110, 38);
        if !pending {
            self.targets.push((a, Action::Tool(Save)));
        }
        pill(
            c,
            a,
            "成对另存",
            if pending {
                0x284451
            } else if self.hover == Some(Action::Tool(Save)) {
                0x8FF2D2
            } else {
                0x61DEB9
            },
            if pending { 0x8FA5B3 } else { 0x103A37 },
            15,
        );
    }

    fn edit_panel(&mut self, c: &Canvas) {
        use Tool::*;
        let s = self.scene.as_ref().unwrap();
        let e = &s.edit;
        let failed = self
            .session
            .as_ref()
            .and_then(|l| l.preview_error.as_deref());
        let idle = !e.pending() && failed.is_none() && self.writing.is_none();
        let mut button = |r: R, t: Tool, name: &str, active: bool, primary: bool| {
            let hover = Some(Action::Tool(t)) == self.hover;
            let bg = if !active {
                GRAY
            } else if primary {
                if hover {
                    0x056154
                } else {
                    ACCENT
                }
            } else if hover {
                MINT
            } else {
                PAPER
            };
            let fg = if !active {
                0x95A6B4
            } else if primary {
                PAPER
            } else {
                INK
            };
            c.panel(
                r,
                7,
                bg,
                if !active || primary {
                    bg
                } else if hover {
                    ACCENT
                } else {
                    0xC9D8E2
                },
            );
            c.text(r, name, 14, primary, fg, MID);
            if active {
                self.targets.push((r, Action::Tool(t)));
            }
        };
        c.text(R(21, 79, 130, 30), "三维选区", 18, true, INK, LEFT);
        let n = e.locks.len();
        button(
            R(181, 78, 107, 31),
            Locks,
            &format!("锁区列表  {n}"),
            n > 0 && idle,
            false,
        );
        let has = e.area.is_some();
        c.panel(R(20, 120, 268, 71), 8, GRAY, STROKE);
        if let Some(a) = &e.area {
            let [x, y, z] = a.bounds.min;
            let [u, v, w] = a.bounds.max;
            let range = |i, j| {
                if i == j {
                    format!("{i}")
                } else {
                    format!("{i}~{j}")
                }
            };
            c.text(
                R(33, 126, 168, 26),
                &format!("{}  ·  {} 格", a.name, a.count()),
                14,
                true,
                INK,
                LEFT,
            );
            c.text(
                R(33, 153, 244, 30),
                &format!(
                    "X {}    Y {}    Z {}",
                    range(x, u),
                    range(y, v),
                    range(z, w)
                ),
                13,
                false,
                MUTED,
                LEFT,
            );
            button(R(222, 126, 55, 26), Clear, "清除", true, false);
        } else {
            c.text(
                R(33, 127, 243, 26),
                "单击选格，Shift + 单击框选",
                14,
                true,
                INK,
                LEFT,
            );
            c.text(
                R(33, 154, 239, 26),
                "修改空气格可直接输入三维坐标",
                13,
                false,
                MUTED,
                LEFT,
            );
        }
        button(R(20, 201, 129, 33), Bounds, "设置坐标", true, false);
        button(
            R(159, 201, 129, 33),
            Room,
            "按分区选取",
            s.filter.is_some(),
            false,
        );
        button(R(20, 243, 129, 34), Protect, "锁定这里", idle && has, false);
        let only = e.locks.iter().find(|l| l.only);
        button(
            R(159, 243, 129, 34),
            Only,
            if only.is_some() {
                "已限制范围"
            } else {
                "只改这里"
            },
            idle && has && only.is_none(),
            false,
        );
        let message = if let Some(l) = only {
            format!("仅允许修改 {} 格  ·  保护优先", l.area.count())
        } else if n != 0 {
            format!("已保护 {n} 个范围，含区内空气")
        } else {
            "未设限制  ·  保护范围包含空气".into()
        };
        c.text(
            R(22, 283, 267, 24),
            &message,
            13,
            false,
            if n == 0 { MUTED } else { ACCENT },
            LEFT,
        );
        c.fill(R(0, 318, SIDE - 1, 1), STROKE);
        c.text(R(21, 330, 135, 30), "局部修改", 17, true, INK, LEFT);
        c.text(
            R(135, 330, 153, 30),
            "先预览，再整笔保留",
            13,
            false,
            MUTED,
            RIGHT,
        );
        let single = e.area.as_ref().is_none_or(|a| a.count() == 1);
        button(
            R(20, 371, 129, 35),
            Paint,
            if single {
                "修改方块"
            } else {
                "批量填充"
            },
            has && idle,
            false,
        );
        button(R(159, 371, 129, 35), Erase, "设为空气", has && idle, false);
        button(
            R(20, 416, 268, 37),
            ImportPatch,
            "导入修改清单  .json",
            idle,
            idle,
        );
        if let Some(error) = failed {
            c.text(
                R(20, 463, 270, 29),
                "候选不可用 · 已提交稿只读",
                15,
                true,
                0xBE5745,
                LEFT,
            );
            c.text(R(20, 494, 270, 30), error, 13, false, MUTED, LEFT);
            button(R(20, 534, 129, 38), RetryPreview, "补齐后重试", true, true);
            button(R(159, 534, 129, 38), Discard, "放弃候选", true, false);
        } else if let Some(count) = e.counts() {
            c.text(
                R(21, 465, 264, 28),
                &format!(
                    "{}  ·  {} 格",
                    if self
                        .session
                        .as_ref()
                        .is_some_and(|l| l.ws.book.candidate_actor.as_deref() == Some("ai"))
                    {
                        "AI 候选"
                    } else {
                        "候选差异"
                    },
                    count.total()
                ),
                15,
                true,
                INK,
                LEFT,
            );
            for (i, (name, n, col)) in [
                ("新增", count.add, ACCENT),
                ("删除", count.remove, 0xBE5745),
                ("替换", count.replace, 0xAD6C15),
            ]
            .into_iter()
            .enumerate()
            {
                let x = 20 + i as i32 * 93;
                c.fill(R(x, 501, 4, 16), col);
                c.text(
                    R(x + 10, 494, 75, 30),
                    &format!("{name} {n}"),
                    14,
                    true,
                    col,
                    LEFT,
                );
            }
            button(R(20, 534, 129, 38), Accept, "保留修改", true, true);
            button(R(159, 534, 129, 38), Discard, "放弃候选", true, false);
        } else {
            c.panel(R(20, 471, 268, 92), 8, GRAY, GRAY);
            c.text(R(32, 477, 243, 26), "工作副本", 14, true, INK, LEFT);
            c.text(
                R(32, 504, 245, 23),
                "Ctrl + Z 撤销     Ctrl + Y 重做",
                13,
                false,
                MUTED,
                LEFT,
            );
            c.text(
                R(32, 528, 245, 23),
                "Ctrl + S 成对另存到新目录",
                13,
                false,
                MUTED,
                LEFT,
            );
        }
        if c.h >= 680 {
            c.fill(R(0, 588, SIDE - 1, 1), STROKE);
            c.text(
                R(21, 599, 115, 32),
                status(s.pair.info.status),
                14,
                true,
                MUTED,
                LEFT,
            );
            if s.pair.info.status == Status::NeedsReview {
                button(R(150, 597, 138, 34), Confirm, "确认分区可用", idle, false);
            } else {
                c.text(
                    R(110, 599, 177, 32),
                    "保留原始文件",
                    13,
                    false,
                    MUTED,
                    RIGHT,
                );
            }
        }
        if c.h > 735 {
            c.text(
                R(21, 645, 265, 26),
                "在“文件与分区”中选中房间，",
                13,
                false,
                MUTED,
                LEFT,
            );
            c.text(
                R(21, 670, 265, 26),
                "再用“按分区选取”指定上下高度。",
                13,
                false,
                MUTED,
                LEFT,
            );
        }
    }
}
