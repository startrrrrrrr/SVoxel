//! 待选文件与当前视口的生命周期分开。工作线程永远不直接修改场景。
use crate::{
    chunks::Mesh,
    editor::{Area, Bounds, Editor},
};
use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver, TryRecvError},
};
use svoxel::{
    pair::{self, Pair, Status},
    Cell,
};

type Check = Result<Pair, String>;
#[derive(Default)]
pub struct Import {
    pub paths: [Option<PathBuf>; 2],
    generation: u64,
    running: Option<(u64, Receiver<Check>)>,
    pub result: Option<Check>,
}

impl Import {
    pub fn choose(&mut self, slot: usize, path: PathBuf) {
        self.paths[slot] = Some(path);
        self.invalidate();
        self.start();
    }

    pub fn cancel(&mut self) {
        self.invalidate();
        self.paths = [None, None];
    }

    fn invalidate(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.result = None;
    }

    fn start(&mut self) {
        // 最多一个解压线程。快速改选时只排最新的一次，旧结果不得覆盖当前槽位。
        if self.running.is_some() {
            return;
        }
        let [Some(a), Some(b)] = self.paths.clone() else {
            return;
        };
        let (tx, rx) = mpsc::channel();
        self.running = Some((self.generation, rx));
        std::thread::spawn(move || {
            let _ = tx.send(pair::read_for_edit(&a, &b));
        });
    }

    pub fn poll(&mut self) -> bool {
        let Some((id, rx)) = &self.running else {
            return false;
        };
        let result = match rx.try_recv() {
            Ok(r) => r,
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => Err("读取任务中断，请重新选择".into()),
        };
        let current = *id == self.generation;
        self.running = None;
        if current {
            self.result = Some(result);
        } else {
            drop(result);
            self.start();
        }
        true
    }

    pub fn load(&mut self) -> Option<Scene> {
        if !matches!(self.result, Some(Ok(_))) {
            return None;
        }
        let pair = self.result.take()?.ok()?;
        // 这里移动的是通过核验的对象，不按相同文件名二次打开。
        self.cancel();
        Some(Scene::new(pair))
    }
}

pub fn status(s: Status) -> &'static str {
    match s {
        Status::Ready => "已分区",
        Status::Unassigned => "未分区",
        Status::NeedsReview => "待复核",
    }
}

#[derive(Clone, Copy)]
pub struct View {
    pub yaw: f32,
    pub pitch: f32,
    pub zoom: f32,
    pub pan: [f32; 2],
    pub perspective: bool,
    pub axis: usize,
    pub limit: i32,
    pub single: bool,
}
impl View {
    pub fn visible(&self, p: Cell) -> bool {
        p[self.axis] <= self.limit && (!self.single || p[self.axis] == self.limit)
    }
}

pub struct Scene {
    pub pair: Pair,
    pub view: View,
    pub picked: Option<usize>,
    pub anchor: Option<usize>,
    pub floor: usize,
    pub filter: Option<usize>,
    pub show_zones: bool,
    pub first_region: usize,
    pub colors: Vec<u32>,
    pub mesh: Mesh,
    pub edit: Editor,
}

impl Scene {
    pub fn new(pair: Pair) -> Self {
        let mut s = Self::data(pair);
        s.build_mesh();
        s
    }
    pub fn build_mesh(&mut self) {
        self.mesh = Mesh::new(&self.pair);
    }
    /// 无窗口的批量处理和查询只需要格点及编辑规则。
    pub fn data(pair: Pair) -> Self {
        let mesh = Mesh::default();
        let mut s = Scene {
            pair,
            view: View {
                yaw: 0.64,
                pitch: 0.44,
                zoom: 1.,
                pan: [0.; 2],
                perspective: false,
                axis: 1,
                limit: 0,
                single: false,
            },
            picked: None,
            anchor: None,
            floor: 0,
            filter: None,
            show_zones: false,
            first_region: 0,
            colors: vec![],
            mesh,
            edit: Editor::default(),
        };
        s.full();
        s
    }
    pub fn range(&self, axis: usize) -> (i32, i32) {
        let min = self.pair.info.schematic_offset[axis];
        (min, min + self.pair.info.size[axis] as i32 - 1)
    }
    pub fn reset(&mut self) {
        self.view.yaw = 0.64;
        self.view.pitch = 0.44;
        self.view.zoom = 1.;
        self.view.pan = [0.; 2];
        self.full();
    }
    pub fn full(&mut self) {
        self.view.single = false;
        self.set_cut(self.view.axis, self.range(self.view.axis).1);
        self.show_zones = false;
        self.filter = None;
        self.colors.clear();
    }
    pub fn set_cut(&mut self, axis: usize, value: i32) {
        let (lo, hi) = self.range(axis);
        self.view.axis = axis;
        self.view.limit = value.clamp(lo, hi);
        if self
            .picked
            .is_some_and(|i| !self.view.visible(self.pair.cell(i)))
            || self
                .anchor
                .is_some_and(|i| !self.view.visible(self.pair.cell(i)))
        {
            self.picked = None;
            self.anchor = None;
        }
    }
    pub fn zone(&mut self, floor: usize, filter: Option<usize>) {
        let Some(l) = self.pair.info.levels.get(floor) else {
            return;
        };
        let y = l.y;
        self.show_zones = true;
        self.picked = None;
        self.anchor = None;
        self.floor = floor;
        self.filter = filter;
        self.refresh_colors();
        self.view.single = false;
        self.set_cut(1, y);
    }
    pub fn refresh_colors(&mut self) {
        let l = &self.pair.info.levels[self.floor];
        let y = l.y;
        let filter = self.filter;
        let [w, _, d] = self.pair.info.size;
        self.colors = vec![0; w * d];
        for (j, r) in l.regions.iter().enumerate() {
            if filter.is_some_and(|i| i != j) {
                continue;
            }
            for &[x, z] in &r.cells {
                if let Some(i) = self.pair.index([x, y, z]) {
                    self.colors[i % (w * d)] = ZONE[j % ZONE.len()];
                }
            }
        }
    }
    pub fn selection(&self) -> Option<(Cell, Cell)> {
        let a = self.pair.cell(self.anchor?);
        let b = self.pair.cell(self.picked?);
        Some((
            std::array::from_fn(|i| a[i].min(b[i])),
            std::array::from_fn(|i| a[i].max(b[i])),
        ))
    }
    pub fn pick(&mut self, index: Option<usize>, extend: bool) {
        self.anchor = if extend && index.is_some() {
            self.anchor.or(self.picked)
        } else {
            None
        };
        self.picked = index;
        self.edit.area = index.and_then(|i| {
            let p = self.pair.cell(i);
            let (min, max) = self.selection().unwrap_or((p, p));
            Area::from_box(Bounds { min, max }).ok()
        });
    }
}

pub const ZONE: [u32; 10] = [
    0x16B89D, 0x528CFA, 0xEC9C41, 0x996ADD, 0xE96975, 0x20A5CF, 0x88AE38, 0xAF7558, 0xB863A5,
    0x607C94,
];
