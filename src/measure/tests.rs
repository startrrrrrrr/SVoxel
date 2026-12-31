use super::objects::Shape;
use super::*;
const EAVE: &str = include_str!("../../examples/measure/eave.json");
const WALL: &str = include_str!("../../examples/surfaces/01_planar.json");
const HOUSE: &str = include_str!("../../examples/space_house.json");
fn call(text: &str, solid: bool, queries: Value, previous: Option<&Snapshot>) -> Value {
    let data = json!({"revision":"r2","queries":queries}).to_string();
    let s = run(&data, "r2", text, true, solid, &[], previous).unwrap();
    serde_json::from_str::<Value>(&s).unwrap()["results"].clone()
}
fn old(s: &str, solid: bool) -> Snapshot {
    Snapshot {
        revision: "r1".into(),
        text: s.into(),
        unified: true,
        solid,
        block_revisions: vec![],
    }
}
fn near(v: &Value, n: f64) {
    assert!((v.as_f64().unwrap() - n).abs() < 1e-7, "{v} != {n}")
}
fn segment(a: P, b: P) -> Shape {
    let t = (b - a).unit().unwrap();
    Shape::Line(vec![a, b], [t, t])
}
fn rect(x: f64, z: f64, w: f64, d: f64) -> Shape {
    let (a, b, c, e) = (
        P(x, 0., z),
        P(x + w, 0., z),
        P(x + w, 0., z + d),
        P(x, 0., z + d),
    );
    Shape::Surface(vec![[a, b, c], [a, c, e]])
}
#[test]
fn fractional_overhang_has_plane_normal_offsets_coverage_and_two_distinct_angles() {
    let q: Value = serde_json::from_str(include_str!("../../examples/measure/query.json")).unwrap();
    let v = call(EAVE, false, q["queries"].clone(), None);
    near(&v[0]["area"], 40.);
    near(&v[0]["plane"]["d"], 12.);
    near(&v[0]["plane"]["normal"][2], 1.);
    near(&v[1]["min"][2], 13.5);
    near(&v[2]["min_distance"], 1.5);
    near(&v[2]["signed_offsets_b"][1], 1.5);
    near(&v[2]["span_projection"]["fraction_a"], 1.);
    near(&v[2]["angle_deg"], 0.);
    near(&v[3]["angle_deg"], 90.);
    near(&v[3]["signed_offsets_b"][0], -4.);
    assert_eq!(v[3]["topology"], "touching");
    let neg = call(
        EAVE,
        false,
        json!([{"op":"relate","a":"face:wall","b":"edge:eave","toward":[0,0,-1]}]),
        None,
    );
    near(&neg[0]["signed_offsets_b"][0], -1.5);
}
#[test]
fn a_hole_removes_area_and_does_not_intersect_a_passing_ray() {
    let scene = Scene::new(WALL, true, false, &[]).unwrap();
    let w = scene.get("face:wall_face").unwrap();
    near(&w.describe(None).unwrap()["area"], 162.);
    let through = segment(P(8., 6., -1.), P(8., 6., 1.));
    let r = relation::relate(&w.shape, &through, None, None).unwrap();
    near(&r["min_distance"], 2.);
    assert_eq!(r["topology"], "disjoint");
    let bridge = segment(P(1., 6., 0.), P(14., 6., 0.));
    assert_eq!(
        relation::relate(&w.shape, &bridge, None, None).unwrap()["topology"],
        "overlap"
    );
    let proj = projection::project(&w.shape, &w.shape, "xy", true).unwrap();
    near(&proj["overlap_area"], 162.);
    near(&proj["fraction_b"], 1.);
    let flat = projection::project(&w.shape, &w.shape, "xz", false).unwrap();
    assert!(flat["fraction_a"].is_null());
}
#[test]
fn projection_unions_folds_and_splits_crossing_slopes() {
    let t = [P(0., 0., 0.), P(4., 0., 0.), P(0., 0., 4.)];
    let a = Shape::Surface(vec![t, t.map(|p| p + P(0., 2., 0.))]);
    let b = Shape::Surface(vec![[P(0., 1., 0.), P(4., 1., 0.), P(4., 1., 4.)]]);
    let v = projection::project(&a, &b, "xz", true).unwrap();
    near(&v["area_a"], 8.);
    near(&v["overlap_area"], 4.);
    near(&v["fraction_a"], 0.5);
    assert_eq!(v["strip_count"], 2);
    let v = projection::project(
        &rect(14.6, 7., 1.2, 3.),
        &rect(10., 7.2, 5.8, 0.9),
        "xz",
        false,
    )
    .unwrap();
    near(&v["overlap_area"], 1.08);
}
#[test]
fn point_edge_face_topology_uses_bounded_objects() {
    let r = rect(0., 0., 8., 5.);
    let rel = |b: &Shape| relation::relate(&r, b, None, None).unwrap();
    for (s, k) in [
        (Shape::Point(P(3., 0., 1.)), "contains"),
        (rect(0., 0., 8., 5.), "coincident"),
        (rect(1., 1., 4., 2.), "contains"),
        (rect(-1., -1., 12., 12.), "within"),
        (rect(7., 0., 3., 2.), "overlap"),
        (rect(8., 0., 2., 2.), "touching"),
        (rect(9., 0., 1., 1.), "disjoint"),
        (segment(P(4., -1., 2.), P(4., 1., 2.)), "intersecting"),
        (segment(P(0., 1., 2.), P(0., 0., 2.)), "touching"),
    ] {
        assert_eq!(rel(&s)["topology"], k);
    }
    let p = rel(&Shape::Point(P(3., 2., 2.)));
    near(&p["min_distance"], 2.);
    near(&p["max_distance"], 38_f64.sqrt());
    near(&p["nearest"][0][0], 3.);
    near(&p["vertical_gap"], 2.);
}
#[test]
fn segment_minimum_can_be_inside_both_segments_and_tangency_uses_end_directions() {
    let a = segment(P(-2., 0., 0.), P(2., 0., 0.));
    let b = segment(P(0., 1., -3.), P(0., 1., 3.));
    let v = relation::relate(&a, &b, None, None).unwrap();
    near(&v["min_distance"], 1.);
    near(&v["max_distance"], 14_f64.sqrt());
    near(&v["angle_deg"], 90.);
    let b = segment(P(0., 0., -3.), P(0., 0., 3.));
    assert_eq!(
        relation::relate(&a, &b, None, None).unwrap()["topology"],
        "intersecting"
    );
    let b = Shape::Line(
        vec![P(2., 0., 0.), P(3., 1., 0.), P(4., 3., 0.)],
        [P(1., 0., 0.), P(0., 1., 0.)],
    );
    assert_eq!(
        relation::relate(&a, &b, None, None).unwrap()["topology"],
        "tangent"
    );
}

fn routes(m: &crate::Model, w: u32, step: u32) -> Value {
    let walk:walk::Walk=serde_json::from_value(json!({"min":[0,1,0],"max":[7,2,6],"height":2,"step":step,"width":w,"from":[1,1,1],"to":[5,1,1]})).unwrap();
    walk.run(m).unwrap()
}
fn ground() -> crate::Model {
    let mut m = Scene::new(EAVE, true, false, &[]).unwrap().model;
    m.blocks.clear();
    for x in 0..=7 {
        for z in 0..=6 {
            m.blocks.insert([x, 0, z], crate::frame::swatch("floor"));
        }
    }
    m
}
#[test]
fn shortest_and_widest_route_differ_and_dividers_can_disconnect() {
    let mut m = ground();
    let block = crate::frame::swatch("floor");
    for z in [0, 2, 3, 6] {
        m.blocks.insert([3, 2, z], block.clone());
    }
    let a = routes(&m, 1, 0);
    assert_eq!(a["components"], 1);
    assert_eq!(a["widest_width"], 2);
    assert_eq!(a["shortest"]["steps"], 4);
    assert_eq!(a["shortest"]["bottleneck_width"], 1);
    let b = routes(&m, 2, 0);
    assert_eq!(b["shortest"]["steps"], 10);
    for z in [1, 4, 5] {
        m.blocks.insert([3, 2, z], block.clone());
    }
    let c = routes(&m, 1, 0);
    assert_eq!(c["components"], 2);
    assert_eq!(c["reachable"], false);
}
#[test]
fn stairs_require_headroom_on_lower_side_and_no_floating_steps() {
    let mut m = ground();
    let block = crate::frame::swatch("floor");
    for z in 0..=6 {
        m.blocks.insert([3, 1, z], block.clone());
    }
    assert_eq!(routes(&m, 1, 0)["reachable"], false);
    assert_eq!(routes(&m, 1, 1)["reachable"], true);
    for z in 0..=6 {
        m.blocks.insert([2, 3, z], block.clone());
    }
    assert_eq!(routes(&m, 1, 1)["reachable"], false);
    for z in 0..=6 {
        m.blocks.remove(&[2, 3, z]);
        m.blocks.remove(&[2, 0, z]);
    }
    assert_eq!(routes(&m, 1, 1)["reachable"], false);
}
#[test]
fn instances_and_shared_faces_are_affected_without_touching_the_source_edge() {
    let original = include_str!("../../examples/surfaces/06_parametric_eave.json");
    let mut d: Value = serde_json::from_str(original).unwrap();
    d["parameters"]["depth"] = json!(7);
    let result = call(
        &d.to_string(),
        false,
        json!([{"op":"changes"},{"op":"changes","objects":["point:row.1.J","face:north"]}]),
        Some(&old(original, false)),
    );
    let changed = result[0]["changed"].as_array().unwrap();
    for key in [
        "point:row.2.J",
        "edge:row.1.e1",
        "path:row.2.eave",
        "face:north",
        "face:south",
    ] {
        assert!(changed.contains(&json!(key)), "{key}")
    }
    assert!(!changed.contains(&json!("edge:e1")));
    near(
        &result[1]["details"]["point:row.1.J"]["centroid_delta"][2],
        1.,
    );
    assert!(
        result[1]["details"]["face:north"]["area_delta"]
            .as_f64()
            .unwrap()
            > 0.
    );
}
#[test]
fn spatial_volume_uses_the_actual_cells_and_moving_an_opening_changes_its_boundary() {
    let mut d: Value = serde_json::from_str(HOUSE).unwrap();
    d["points"]["door0"]["distance"] = json!(9);
    let v = call(
        &d.to_string(),
        true,
        json!([{"op":"solid"},{"op":"solid","space":"space:一层/entry"},
        {"op":"describe","object":"space:一层/entry"},{"op":"changes","objects":["boundary:一层/中墙"]}]),
        Some(&old(HOUSE, true)),
    );
    assert!(v[0]["occupied_volume"].as_u64().unwrap() > 0);
    let n = v[1]["footprint"].as_u64().unwrap();
    near(&v[2]["area"], n as f64);
    assert_eq!(
        v[1]["empty_volume"].as_u64().unwrap() + v[1]["occupied_volume"].as_u64().unwrap(),
        n * 5
    );
    assert_eq!(v[3]["changed"], json!(["boundary:一层/中墙"]));
    assert_eq!(
        v[3]["details"]["boundary:一层/中墙"]["opening_cells_added"],
        4
    );
}

#[test]
fn moving_eave_reports_difference_of_relationships() {
    let mut d: Value = serde_json::from_str(EAVE).unwrap();
    d["parameters"]["z"] = json!(14);
    let r = call(
        &d.to_string(),
        false,
        json!([
            {"op":"relate","a":"face:wall","b":"edge:eave","toward":[0,0,1],"compare":true},
            {"op":"project","a":"face:roof","b":"face:roof","plane":"xz","compare":true}
        ]),
        Some(&old(EAVE, false)),
    );
    near(&r[0]["delta"]["min_distance"], 0.5);
    near(&r[0]["delta"]["signed_offsets_b"][0], 0.5);
    near(&r[1]["delta"]["overlap_area"], 4.);
}

#[test]
fn splitting_at_a_crossing_does_not_change_topology() {
    let mid = P(4., 0., 2.);
    let wall = rect(0., 0., 8., 5.);
    let split = |d: P| Shape::Line(vec![mid - d, mid, mid + d], [d, d]);
    let x = split(P(1., 0., 0.));
    let whole = segment(P(3., 0., 2.), P(5., 0., 2.));
    let test = |a: &Shape, b: &Shape, k: &str| {
        for (a, b) in [(a, b), (b, a)] {
            let v = relation::relate(a, b, None, None).unwrap();
            assert_eq!(v["topology"], k);
            near(&v["min_distance"], 0.);
        }
    };
    for up in [P(0., 1., 0.), P(0., -1., 0.)] {
        let y = split(up);
        for other in [&wall, &x, &whole] {
            test(&y, other, "intersecting");
            test(&segment(mid, mid + up), other, "touching");
        }
        let bend = Shape::Line(vec![mid - up, mid, mid + up + P(1., 0., 0.)], [up, up]);
        test(&bend, &wall, "intersecting");
        let bounce = Shape::Line(vec![mid + up, mid, mid + up + P(1., 0., 0.)], [up, up]);
        test(&bounce, &wall, "touching");
    }
}

#[test]
fn decimal_split_has_the_same_crossing_in_both_directions() {
    let (a, b, c) = (P(10.8, 3., 6.3), P(12.4, 3., 6.3), P(11.6, 3., 6.3));
    let (d, e) = (P(14.1, 3., 3.4), P(9.1, 3., 9.2));
    for (x, y) in [(a, b), (b, a)] {
        let dir = (y - x).unit().unwrap();
        let line = Shape::Line(vec![x, c, y], [dir, dir]);
        let topology = |s| relation::relate(&line, &s, None, None).unwrap()["topology"].clone();
        for (p, q) in [(d, e), (e, d)] {
            assert_eq!(topology(segment(p, q)), "intersecting");
            assert_eq!(topology(segment(p, c)), "touching");
            let dy = P(0., 1e-5, 0.);
            assert_eq!(topology(segment(p + dy, q + dy)), "disjoint");
        }
    }
}

#[test]
fn finite_plane_intersection_requires_interior_on_both_sides() {
    fn panel(lo: f64, hi: f64) -> Shape {
        let (a, b, c, d) = (P(lo, -2., 2.), P(hi, -2., 2.), P(hi, 2., 2.), P(lo, 2., 2.));
        Shape::Surface(vec![[a, b, c], [a, c, d]])
    }
    fn check(a: &Shape, b: &Shape, expected: &str) {
        for (x, y) in [(a, b), (b, a)] {
            assert_eq!(
                relation::relate(x, y, None, None).unwrap()["topology"],
                expected
            );
        }
    }
    let floor = rect(0., 0., 4., 4.);
    for (x, kind) in [(3., "intersecting"), (4., "touching"), (5., "disjoint")] {
        check(&floor, &panel(x, x + 4.), kind);
    }
    // 交线正好在三角网格的内缝上。
    let split = |z: f64| match rect(0., z, 4., 2.) {
        Shape::Surface(v) => v,
        _ => unreachable!(),
    };
    let mut floor = split(0.);
    floor.extend(split(2.));
    check(&Shape::Surface(floor), &panel(1., 3.), "intersecting");
    // 两侧各有面，但只在局部边界接触。额外面片不能填补缺少的一侧。
    let mut local = split(0.);
    if let Shape::Surface(other) = rect(3., 2., 1., 2.) {
        local.extend(other);
    }
    check(&Shape::Surface(local), &panel(0., 2.), "touching");
    // 两个分离的片段只在端点遇到同一条穿过缺口的面。
    let mut hole = Vec::new();
    for x in [0., 3.] {
        if let Shape::Surface(strip) = rect(x, 0., 1., 4.) {
            hole.extend(strip);
        }
    }
    check(&Shape::Surface(hole), &panel(1., 3.), "touching");
}
