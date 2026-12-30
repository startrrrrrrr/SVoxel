use serde_json::{json, Value};
use svoxel::{build, parse, Model};

fn compile(v: &Value) -> Result<Model, String> {
    build(&parse(&v.to_string())?)
}

fn house() -> Value {
    serde_json::from_str(include_str!("../examples/house.json")).unwrap()
}

fn blank() -> Value {
    json!({"schema":"svoxel.frame.v1","points":{},"curves":[],"paths":[]})
}

fn edge(v: &mut Value, role: &str, a: [i32; 3], b: [i32; 3]) {
    let i = v["curves"].as_array().unwrap().len();
    let (p, q, id) = (format!("p{i}"), format!("q{i}"), format!("l{i}"));
    v["points"][&p] = json!(a);
    v["points"][&q] = json!(b);
    v["curves"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":id,"type":"line","points":[p,q]}));
    v["paths"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":id,"role":role,"edges":[id]}));
}

#[test]
fn default_frame_leaves_floor_walls_roof_and_openings_empty() {
    let m = compile(&house()).unwrap();
    assert_eq!(m.schema, "svoxel.geometry.v1");
    assert_eq!(m.size, [13, 11, 9]);
    assert_eq!(m.block_count, 152);
    assert!(m.edges.iter().all(|e| e.references > 0));
    for pt in [[6, 0, 4], [6, 2, 8], [0, 3, 4], [6, 6, 4], [3, 8, 4]] {
        assert!(!m.edges.iter().any(|e| e.cells.contains(&pt)));
    }
}

fn panel(order: [usize; 3], slope: i32) -> Value {
    let mut v = blank();
    for j in 0..4 {
        for i in 0..3 {
            let p = |x| order.map(|axis| [x - 12, j - 7, slope * j][axis]);
            let (a, b) = if (i + j) % 2 == 0 {
                (i, i + 1)
            } else {
                (i + 1, i)
            };
            edge(&mut v, if i == 1 { "stair" } else { "roof" }, p(a), p(b));
        }
    }
    v
}

#[test]
fn geometry_keeps_split_reversed_and_sloped_panels_on_all_axes() {
    for order in [
        [0, 1, 2],
        [1, 2, 0],
        [2, 0, 1],
        [0, 2, 1],
        [2, 1, 0],
        [1, 0, 2],
    ] {
        for slope in [-1, 0, 1] {
            assert_eq!(compile(&panel(order, slope)).unwrap().block_count, 16);
        }
    }
}

#[test]
fn role_style_never_controls_the_shape() {
    for role in [
        "foundation",
        "beam",
        "column",
        "brace",
        "floor",
        "opening",
        "stair",
        "partition",
        "roof",
        "自定义用途",
    ] {
        let mut v = blank();
        edge(&mut v, role, [0, 0, 0], [4, 4, 1]);
        edge(&mut v, role, [10, 0, 0], [10, 1, 0]);
        let m = compile(&v).unwrap();
        assert_eq!(m.block_count, 12);
        assert_eq!(m.paths[0].role, role);
    }
    let mut v = blank();
    edge(&mut v, "roof", [0, 0, 0], [1, 0, 0]);
    v["points"]["q0"] = json!([0.1, 0.1, 0.1]);
    assert_eq!(compile(&v).unwrap().block_count, 1);
}

#[test]
fn drawing_keeps_blocked_openings_and_disconnected_components_for_ai_review() {
    for role in ["opening", "roof", "stair"] {
        let mut v = house();
        v["paths"].as_array_mut().unwrap().last_mut().unwrap()["role"] = json!(role);
        edge(&mut v, "beam", [4, 2, 8], [8, 2, 8]);
        edge(&mut v, "roof", [17, 2, 4], [17, 5, 4]);
        let m = compile(&v).unwrap();
        for cell in [[5, 2, 8], [17, 4, 4]] {
            assert!(m.edges.iter().any(|e| e.cells.contains(&cell)))
        }
        assert!(serde_json::to_value(&m).unwrap().get("warnings").is_none());
    }
}

#[test]
fn nearby_joists_low_posts_and_suspended_shapes_are_never_edited() {
    let mut v = blank();
    for z in [0, 1, 2, 4, 6] {
        edge(&mut v, "beam", [0, 4, z], [10, 4, z]);
    }
    for x in [0, 5, 10] {
        edge(&mut v, "column", [x, 0, 0], [x, 4, 0]);
    }
    for pair in [[5, 4, 6], [5, 1, 6], [8, 1, 6], [8, 3, 6], [5, 3, 6]].windows(2) {
        edge(&mut v, "roof", pair[0], pair[1]);
    }
    let m = compile(&v).unwrap();
    assert_eq!(m.edges.len(), 12);
    for cell in [[5, 4, 1], [5, 4, 6], [5, 0, 0], [7, 1, 6]] {
        assert!(m.edges.iter().any(|e| e.cells.contains(&cell)))
    }
}
#[test]
fn stair_treads_and_well_beams_are_drawn_in_both_directions() {
    for swap in [false, true] {
        let p = |x, y, z| if swap { [z, y, -x] } else { [x, y, z] };
        let mut v = blank();
        for z in [0, 4] {
            edge(&mut v, "stair", p(0, 0, z), p(8, 8, z));
        }
        edge(&mut v, "beam", p(0, 0, 0), p(0, 0, 4));
        compile(&v).unwrap();
        let mut t = v.clone();
        edge(&mut t, "beam", p(4, 4, 0), p(4, 4, 4));
        assert!(compile(&t)
            .unwrap()
            .edges
            .last()
            .unwrap()
            .cells
            .contains(&p(4, 4, 2)));
        let mut well = json!({"id":"梯井","role":"floor","edges":[],"closed":true});
        let n = v["paths"].as_array().unwrap().len();
        for pair in [p(0, 8, 0), p(8, 8, 0), p(8, 8, 4), p(0, 8, 4), p(0, 8, 0)].windows(2) {
            edge(&mut v, "floor", pair[0], pair[1]);
        }
        // 合并为一条闭合路径，各段共用端点 ID。
        for k in n..n + 4 {
            let last = n + (k - n + 1) % 4;
            v["curves"][k]["points"][1] = json!(format!("p{last}"));
            well["edges"]
                .as_array_mut()
                .unwrap()
                .push(json!(format!("l{k}")));
        }
        let paths = v["paths"].as_array_mut().unwrap();
        paths.truncate(n);
        paths.push(well);
        compile(&v).unwrap();
        edge(&mut v, "beam", p(0, 8, 2), p(8, 8, 2));
        assert!(compile(&v)
            .unwrap()
            .edges
            .last()
            .unwrap()
            .cells
            .contains(&p(4, 8, 2)));
    }
}

#[test]
fn oblique_foundation_and_roof_valley_follow_quarter_turns_and_mirrors() {
    let mut baseline = None;
    for mirror in [1, -1] {
        for turn in 0..4 {
            let apply = |mut x, y, mut z: i32| {
                for _ in 0..turn {
                    (x, z) = (z, -x)
                }
                [x * mirror + 17, y - 4, z - 30]
            };
            let mut v = blank();
            edge(&mut v, "foundation", apply(0, 0, 0), apply(20, 0, 0));
            edge(&mut v, "foundation", apply(20, 0, 0), apply(16, 0, 4));
            edge(&mut v, "roof", apply(16, 0, 4), apply(9, 7, 11));
            let m = compile(&v).unwrap();
            let mut normalized = Vec::new();
            for e in m.edges {
                for [x, y, z] in e.cells {
                    let (mut x, mut z) = ((x - 17) * mirror, z + 30);
                    for _ in 0..turn {
                        (x, z) = (-z, x)
                    }
                    normalized.push([x, y + 4, z]);
                }
            }
            assert_eq!(
                baseline.get_or_insert_with(|| normalized.clone()),
                &normalized
            );
        }
    }
}
