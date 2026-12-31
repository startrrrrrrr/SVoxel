//! 所有坐标直接取自本次解析的曲线、网格与分区。平面分区按格中心两侧各半格计算。
use super::{EPS, P};
use crate::{building, curves, layout, surface, Model, Result};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

#[derive(PartialEq)]
pub(super) enum Shape {
    Point(P),
    Line(Vec<P>, [P; 2]),
    Surface(Vec<[P; 3]>),
}

#[derive(PartialEq)]
pub(super) struct Object {
    pub shape: Shape,
    pub info: Value,
    pub openings: Vec<crate::Cell>,
}

#[derive(Clone, Copy)]
pub(super) struct Plane {
    pub normal: P,
    pub origin: P,
}
impl Plane {
    pub fn signed(self, p: P) -> f64 {
        self.normal.dot(p - self.origin)
    }
}

pub(super) struct Scene {
    pub model: Model,
    spec: building::Resolved,
    levels: Vec<layout::Level>,
    index: BTreeMap<String, Option<Index>>,
}
#[derive(Clone, Copy)]
enum Index {
    Point,
    Edge(usize),
    Plan(usize),
    Path(usize),
    Face(usize),
    Space(usize, usize),
    Boundary(usize, usize),
}

impl Scene {
    pub fn new(
        text: &str,
        unified: bool,
        solid: bool,
        edits: &[crate::edits::Batch],
    ) -> Result<Self> {
        let spec = if unified {
            building::resolve(text)?
        } else {
            let frame = crate::parse(text)?;
            building::Resolved {
                target: building::Target::Frame,
                drawing: frame.clone(),
                frame,
                faces: vec![],
                floors: vec![],
            }
        };
        if solid && spec.target != building::Target::Structure {
            return Err("当前稿不含实体".into());
        }
        let (mut model, mut levels, _, _, _) = building::construct(&spec, solid, false)?;
        if !edits.is_empty() {
            crate::edits::apply(&mut model, edits, solid)?;
            layout::refresh_openings(&mut levels, &model.blocks);
        }
        let mut index = BTreeMap::new();
        let mut put = |name: String, ix: Index| {
            index
                .entry(name)
                .and_modify(|v| *v = None)
                .or_insert(Some(ix));
        };
        for id in spec.drawing.points.keys() {
            put(format!("point:{id}"), Index::Point);
        }
        for (i, e) in model.edges.iter().enumerate() {
            put(format!("edge:{}", e.id), Index::Edge(i));
        }
        for (i, c) in spec
            .drawing
            .curves
            .iter()
            .enumerate()
            .filter(|(_, c)| c.plan_only)
        {
            if let Some(id) = &c.id {
                put(format!("edge:{id}"), Index::Plan(i));
            }
        }
        for (i, p) in spec.drawing.paths.iter().enumerate() {
            if !p.id.is_empty() {
                put(format!("path:{}", p.id), Index::Path(i))
            }
        }
        for (i, f) in spec.faces.iter().enumerate() {
            put(format!("face:{}", f.id), Index::Face(i))
        }
        for (i, l) in levels.iter().enumerate() {
            for (j, s) in l.regions.iter().enumerate() {
                if !s.id.is_empty() {
                    put(format!("space:{}/{}", l.id, s.id), Index::Space(i, j))
                }
            }
            for (j, b) in l.boundaries.iter().enumerate() {
                put(format!("boundary:{}/{}", l.id, b.id), Index::Boundary(i, j))
            }
        }
        Ok(Self {
            model,
            spec,
            levels,
            index,
        })
    }
    pub fn names(&self) -> impl Iterator<Item = &String> {
        self.index.keys()
    }
    fn lookup(&self, name: &str) -> Result<Index> {
        self.index
            .get(name)
            .ok_or_else(|| format!("找不到测量对象 {name}"))?
            .ok_or_else(|| format!("测量对象 {name} 同名，无法唯一定位"))
    }
    fn line(&self, ix: Index) -> Result<(Vec<P>, [P; 2])> {
        match ix {
            Index::Edge(i) => {
                let e = &self.model.edges[i];
                Ok((e.samples.clone(), [e.start_dir, e.end_dir]))
            }
            Index::Plan(i) => {
                let d = &self.spec.drawing;
                let t = curves::trace(d, &d.curves[i], &mut 200_000)?;
                Ok((t.samples, [t.start_dir, t.end_dir]))
            }
            _ => Err("路径需要曲线".into()),
        }
    }
    pub fn volume(&self, name: &str) -> Result<Value> {
        let Index::Space(i, j) = self.lookup(name)? else {
            return Err("局部体积须给出 space:楼层/分区".into());
        };
        let l = &self.levels[i];
        let s = &l.regions[j];
        let top = l.y + self.spec.floors[i].height;
        let total = s.cells.len() as u64 * (top - l.y - 1).max(0) as u64;
        let occupied = self
            .model
            .blocks
            .keys()
            .filter(|&&[x, y, z]| y > l.y && y < top && s.cells.contains(&[x, z]))
            .count() as u64;
        Ok(
            json!({"space":name,"footprint":s.cells.len(),"y_exclusive":[l.y,top],
            "occupied_volume":occupied,"empty_volume":total-occupied}),
        )
    }
    pub fn get(&self, name: &str) -> Result<Object> {
        let mut info = Value::Null;
        let mut openings = vec![];
        let drawing = &self.spec.drawing;
        let shape = match self.lookup(name)? {
            Index::Point => Shape::Point(drawing.points[&name["point:".len()..]]),
            ix @ (Index::Plan(_) | Index::Edge(_)) => {
                let (p, d) = self.line(ix)?;
                Shape::Line(p, d)
            }
            Index::Path(i) => {
                let mut pts = Vec::new();
                let mut ends = [P(0., 0., 0.); 2];
                for key in &drawing.paths[i].edges {
                    let inv = key.starts_with('-');
                    let id = key.strip_prefix('-').unwrap_or(key);
                    let (mut p, mut dirs) = self.line(self.lookup(&format!("edge:{id}"))?)?;
                    if inv {
                        p.reverse();
                        dirs = [dirs[1] * -1., dirs[0] * -1.];
                    }
                    if pts.is_empty() {
                        ends[0] = dirs[0]
                    } else if pts.last() != p.first() {
                        return Err(format!("{name} 在 {key} 处断开，不能补线测长"));
                    }
                    if pts.len() + p.len() > 400_000 {
                        return Err("路径测量采样量过大".into());
                    }
                    ends[1] = dirs[1];
                    pts.extend(p.into_iter().skip(usize::from(!pts.is_empty())));
                }
                if pts.len() < 2 {
                    return Err(format!("路径 {name} 没有长度"));
                }
                Shape::Line(pts, ends)
            }
            Index::Face(i) => {
                let (tris, err) = surface::measure(drawing, &self.model, &self.spec.faces[i])?;
                info = json!({"mesh_error_bound":err,"triangles":tris.len()});
                Shape::Surface(tris)
            }
            Index::Space(i, j) => {
                let l = &self.levels[i];
                let s = &l.regions[j];
                let h = self.spec.floors[i].height;
                info = json!({"slab_y":l.y,"floor_interval":h,"tiles":s.cells.len(),"basis":"region_tiles"});
                Shape::Surface(tile_mesh(&s.cells, l.y))
            }
            Index::Boundary(i, j) => {
                let l = &self.levels[i];
                let b = &l.boundaries[j];
                let pts: Vec<_> = b
                    .line
                    .iter()
                    .map(|&[x, z]| P(x as f64, l.y as f64, z as f64))
                    .collect();
                let n = pts.len();
                let ends = [(pts[1] - pts[0]).unit()?, (pts[n - 1] - pts[n - 2]).unit()?];
                openings = b.openings.clone();
                let bounds = (!openings.is_empty()).then(|| {
                    let mut lo = openings[0];
                    let mut hi = lo;
                    for p in &openings {
                        for k in 0..3 {
                            lo[k] = lo[k].min(p[k]);
                            hi[k] = hi[k].max(p[k]);
                        }
                    }
                    [lo, hi]
                });
                info = json!({"basis":"boundary_base_cells","adjacent":b.adjacent,"opening_cells":openings.len(),
                    "opening_bounds":bounds,"construction":b.construction,"floor_interval":self.spec.floors[i].height});
                Shape::Line(pts, ends)
            }
        };
        Ok(Object {
            shape,
            info,
            openings,
        })
    }
}

// 合并每列的连续格，保留孔洞与非矩形边界，避免逐格生成重复三角形。
fn tile_mesh(tiles: &BTreeSet<[i32; 2]>, y: i32) -> Vec<[P; 3]> {
    let mut tris = vec![];
    let mut it = tiles.iter().copied().peekable();
    while let Some([x, z]) = it.next() {
        let mut end = z;
        while it.peek() == Some(&[x, end + 1]) {
            it.next();
            end += 1;
        }
        let p = |x: i32, z: i32| P(x as f64 - 0.5, y as f64, z as f64 - 0.5);
        let (a, b, c, d) = (p(x, z), p(x, end + 1), p(x + 1, end + 1), p(x + 1, z));
        tris.extend([[a, b, c], [a, c, d]]);
    }
    tris
}

impl Shape {
    pub fn vertices(&self) -> &[P] {
        match self {
            Self::Point(p) => std::slice::from_ref(p),
            Self::Line(pts, _) => pts,
            Self::Surface(tris) => tris.as_flattened(),
        }
    }
    pub fn bounds(&self) -> ([f64; 3], [f64; 3]) {
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for p in self.vertices() {
            for (i, x) in p.coords().into_iter().enumerate() {
                lo[i] = lo[i].min(x);
                hi[i] = hi[i].max(x);
            }
        }
        (lo, hi)
    }
    pub fn size_center(&self) -> (f64, P) {
        let origin = self.vertices()[0];
        let mut sum = 0.;
        let mut center = P(0., 0., 0.);
        // 先移到局部原点，避免远坐标下的小跨度丢失精度。
        let mut add = |w: f64, p: P| {
            sum += w;
            center = center + p * w
        };
        match self {
            Self::Point(_) => {}
            Self::Line(pts, _) => {
                for e in pts.windows(2) {
                    add(
                        (e[1] - e[0]).norm(),
                        ((e[0] - origin) + (e[1] - origin)) / 2.,
                    );
                }
            }
            Self::Surface(tris) => {
                for &[a, b, c] in tris {
                    add(
                        (b - a).cross(c - a).norm() / 2.,
                        ((a - origin) + (b - origin) + (c - origin)) / 3.,
                    );
                }
            }
        }
        (
            sum,
            if sum > 0. {
                origin + center / sum
            } else {
                origin
            },
        )
    }
    pub fn plane(&self, toward: Option<P>) -> Result<Option<Plane>> {
        let Self::Surface(tris) = self else {
            return Ok(None);
        };
        let vec = tris
            .iter()
            .map(|&[a, b, c]| (b - a).cross(c - a))
            .max_by(|a, b| a.norm().total_cmp(&b.norm()))
            .unwrap();
        let mut normal = vec / vec.norm();
        let origin = tris[0][0];
        if self
            .vertices()
            .iter()
            .any(|&p| (p - origin).dot(normal).abs() > EPS)
        {
            return Ok(None);
        }
        let sign = if let Some(dir) = toward {
            let d = dir.unit()?.dot(normal);
            if d.abs() < EPS {
                return Err("toward 与平面平行，无法确定法向正侧".into());
            }
            d
        } else {
            normal
                .coords()
                .into_iter()
                .max_by(|x, y| x.abs().total_cmp(&y.abs()))
                .unwrap()
        };
        if sign < 0. {
            normal = normal * -1.
        }
        Ok(Some(Plane { normal, origin }))
    }
    pub fn straight(&self) -> Option<P> {
        let Self::Line(pts, _) = self else {
            return None;
        };
        let v = (*pts.last()? - pts[0]).unit().ok()?;
        pts.iter()
            .all(|&p| v.cross(p - pts[0]).norm() <= EPS)
            .then_some(v)
    }
}
impl Object {
    pub fn describe(&self, toward: Option<P>) -> Result<Value> {
        let s = &self.shape;
        let (lo, hi) = s.bounds();
        let span: [f64; 3] = std::array::from_fn(|i| hi[i] - lo[i]);
        let (size, center) = s.size_center();
        let mut o = json!({"min":lo,"max":hi,"span":span,"height":span[1],"centroid":center,
            "box_center":std::array::from_fn::<_,3,_>(|i|(lo[i]+hi[i])/2.)});
        match s {
            Shape::Point(_) => {}
            Shape::Line(pts, dirs) => {
                o["length"] = json!(size);
                o["endpoints"] = json!([pts.first(), pts.last()]);
                o["tangents"] = json!(dirs);
                o["rise"] = json!(pts.last().unwrap().1 - pts[0].1);
            }
            Shape::Surface(_) => {
                o["area"] = json!(size);
                o["plane"] = json!(s
                    .plane(toward)?
                    .map(|p| json!({"normal":p.normal,"d":p.normal.dot(p.origin),
                "orientation":if toward.is_some(){"toward"}else{"canonical"}})));
            }
        }
        if !self.info.is_null() {
            o["detail"] = self.info.clone();
        }
        Ok(o)
    }
}
