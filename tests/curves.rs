use serde_json::{json, Value};
use svoxel::{build, parse, Directed, Model, Point3D};
const GALLERY: &str = include_str!("../examples/curves.json");
const EAVE: &str = include_str!("../examples/eave_17.json");

fn compile(v: Value) -> Result<Model, String> {
    build(&parse(&v.to_string())?)
}
fn single(points: Value, curve: Value) -> Result<Model, String> {
    compile(json!({"points":points,"curves":[curve]}))
}

#[test]
fn all_six_kinds_share_one_deterministic_lattice() {
    let a = build(&parse(GALLERY).unwrap()).unwrap();
    let b = build(&parse(GALLERY).unwrap()).unwrap();
    assert_eq!(a.size, [71, 15, 37]);
    assert_eq!(a.block_count, 356);
    assert_eq!(a.shared_edges, 1);
    assert_eq!(a.paths.len(), 7);
    assert_eq!(a.paths.iter().filter(|p| p.closed).count(), 3);
    assert_eq!(a.edges.len(), 15);
    assert_eq!(a.mixed_material_visits, 0);
    assert_eq!(a.schematic().unwrap(), b.schematic().unwrap());
    assert_eq!(
        serde_json::to_vec(&a).unwrap(),
        serde_json::to_vec(&b).unwrap()
    );
    for e in &a.edges {
        for pair in e.cells.windows(2) {
            assert_eq!(
                (0..3).map(|i| pair[0][i].abs_diff(pair[1][i])).sum::<u32>(),
                1
            );
        }
    }
}

#[test]
fn reverse_reference_reuses_the_same_edge() {
    let a = build(&parse(GALLERY).unwrap()).unwrap();
    let edge = &a.edges[1];
    let reverse = Directed {
        edge,
        reverse: true,
    };
    assert_eq!((edge.references, edge.reversed_references), (2, 1));
    assert_eq!((reverse.start(), reverse.end()), ("N", "M"));
    for (i, c) in edge.cells.iter().rev().enumerate() {
        assert_eq!(reverse.cell(i), *c)
    }
}

#[test]
fn eave_matches_the_seven_point_example() {
    let a = build(&parse(EAVE).unwrap()).unwrap();
    assert_eq!(a.size, [13, 4, 3]);
    assert_eq!(a.block_count, 23);
    assert_eq!(a.edges[0].end_dir, a.edges[1].start_dir);
    let mut simple: Value = serde_json::from_str(EAVE).unwrap();
    simple.as_object_mut().unwrap().remove("paths");
    simple.as_object_mut().unwrap().remove("schema");
    assert_eq!(
        compile(simple).unwrap().schematic().unwrap(),
        a.schematic().unwrap()
    );
}

#[test]
fn smoothness_is_explicit_and_checked_before_rounding() {
    let mut s = parse(EAVE).unwrap();
    s.points.insert("C3".into(), Point3D(8., 0.01, 0.));
    assert!(build(&s).unwrap_err().contains("切向"));
    s.paths[0].smooth_at.clear();
    assert_eq!(build(&s).unwrap().block_count, 23);
    s.paths[0].smooth_at = vec!["K".to_string()];
    assert!(build(&s).unwrap_err().contains("不是分段接点"));
}

#[test]
fn reverse_path_preserves_tangent_direction() {
    let mut spec = parse(EAVE).unwrap();
    spec.paths[0].edges = vec!["-e2".into(), "-e1".into()];
    let model = build(&spec).unwrap();
    assert_eq!(model.edges[0].reversed_references, 1);
    assert_eq!(model.paths[0].smooth_at, ["J"]);
}

#[test]
fn endpoint_identity_and_closure_are_not_inferred_from_voxel_contact() {
    let mut s = parse(EAVE).unwrap();
    s.paths[0].closed = Some(true);
    assert!(build(&s).unwrap_err().contains("闭合"));
    s.paths[0].closed = Some(false);
    s.points.insert("K".into(), s.points["J"]);
    s.curves[1].points[0] = "K".to_string();
    assert!(build(&s).unwrap_err().contains("未共用"));
    s.paths[0].edges[1] = "unknown".to_string();
    assert!(build(&s).unwrap_err().contains("未知边"));
}

#[test]
fn split_arc_keeps_the_major_side_and_exact_via() {
    let m = single(
        json!({"A":[5,0,0],"P":[-5,0,0],"B":[0,5,0]}),
        json!({"type":"arc3","points":["A","P","B"]}),
    )
    .unwrap();
    let c = &m.edges[0].cells;
    assert!(c.contains(&[-5, 0, 0]));
    assert!(c.contains(&[0, -5, 0]));
    assert_eq!(m.size, [11, 11, 1]);
}

#[test]
fn oblique_arc_through_three_non_axis_aligned_points() {
    let m = single(
        json!({"A":[3,4,0],"P":[0,0,5],"B":[-3,-4,0]}),
        json!({"type":"arc3","points":["A","P","B"]}),
    )
    .unwrap();
    assert!(m.edges[0].cells.contains(&[0, 0, 5]));
    assert!((m.edges[0].start_dir - Point3D(0., 0., 1.)).norm() < 1e-10);
    assert_eq!(m.min, [-3, -4, 0]);
}

#[test]
fn collinear_or_coincident_data_rejected() {
    let p = json!({"A":[0,0,0],"P":[1,1,1],"B":[3,3,3]});
    for edge in [
        json!({"type":"arc3","points":["A","P","B"]}),
        json!({"type":"line","points":["A","A"]}),
        json!({"type":"catmull_rom","points":["A","P","P","B"]}),
        json!({"type":"bezier3","points":["A","A","A","A"]}),
        json!({"type":"ellipse","points":["A","B"],"axes":["A","P","B"]}),
        json!({"type":"helix","points":["A","B"],"axis":["A","P"],"turns":1}),
    ] {
        assert!(single(p.clone(), edge).is_err())
    }
}

#[test]
fn spatial_s_curve_is_not_reduced_to_its_midpoint_chord() {
    let m = single(
        json!({"A":[0,0,0],"C":[0,9,4],"D":[12,-9,-4],"B":[12,0,0]}),
        json!({"type":"bezier3","points":["A","C","D","B"]}),
    )
    .unwrap();
    assert!(m.min[1] <= -2 && m.min[2] < 0 && m.size[1] >= 5 && m.size[2] >= 3);
    assert!(m.edges[0].sample_count > 4);
}

#[test]
fn catmull_passes_every_point_even_with_uneven_spacing() {
    let s = parse(GALLERY).unwrap();
    let m = build(&s).unwrap();
    let c = &m.edges[12].cells;
    for name in ["S0", "S1", "S2", "S3", "S4"] {
        assert!(c.contains(&s.points[name].cell()))
    }
}

#[test]
fn cyclic_catmull_has_a_smooth_seam() {
    let mut s: Value = serde_json::from_str(GALLERY).unwrap();
    s["curves"][12]["points"] = json!(["S0", "S1", "S3", "S2", "S0"]);
    s["paths"][4]["smooth_at"] = json!(["S0"]);
    let m = compile(s).unwrap();
    assert!(m.paths[4].closed);
    assert_eq!(m.edges[12].start_dir, m.edges[12].end_dir);
}

#[test]
fn rotated_ellipse_and_complementary_arc() {
    let mut edge = json!({"type":"ellipse","points":["U","V"],"axes":["O","U","V"]});
    let p = json!({"O":[0,0,0],"U":[4,3,0],"V":[0,0,2]});
    let small = single(p.clone(), edge.clone()).unwrap();
    edge["clockwise"] = json!(true);
    let large = single(p, edge).unwrap();
    assert_eq!(small.min, [0, 0, 0]);
    assert!(large.min[0] < 0 && large.min[2] < 0);
    assert_eq!(small.edges[0].cells.last(), large.edges[0].cells.last());
}

#[test]
fn fractional_helix_accepts_only_the_computed_endpoint() {
    let mut p = json!({"O":[0,0,0],"H":[0,7,0],"A":[3,0,0],"B":[0,7,3]});
    let e = json!({"type":"helix","points":["A","B"],"axis":["O","H"],"turns":-1.25});
    let m = single(p.clone(), e.clone()).unwrap();
    assert_eq!(m.edges[0].cells.last(), Some(&[0, 7, 3]));
    p["B"] = json!([0, 7, -3]);
    assert!(single(p, e).unwrap_err().contains("终点"));
}

#[test]
fn deterministic_diagonal_bridges_negative_half_grid_and_translation() {
    for i in -6..=6 {
        for j in -6..=6 {
            let p = json!({"A":[-2.5,0.5,-3.5],"B":[i,j,5]});
            let a = single(p.clone(), json!({"type":"line","points":["A","B"]})).unwrap();
            let b = single(p, json!({"type":"line","points":["B","A"]})).unwrap();
            assert_eq!(a.edges[0].cells[0], [-2, 1, -3]);
            assert!(a.edges[0].cells.iter().eq(b.edges[0].cells.iter().rev()));
        }
    }
}

#[test]
fn duplicate_ids_unexpected_fields_and_unused_options_fail() {
    assert!(parse(r#"{"points":{"A":[0,0,0],"A":[1,1,1]},"curves":[]}"#).is_err());
    let mut s = parse(EAVE).unwrap();
    s.curves[1].id = Some("e1".into());
    assert!(build(&s).unwrap_err().contains("重复边"));
    let p = json!({"A":[0,0,0],"B":[1,0,0]});
    for e in [
        json!({"type":"line","points":["A","A2"]}),
        json!({"type":"line","points":["A","B"],"typo":1}),
        json!({"type":"line","points":["A","B"],"turns":1}),
        json!({"type":"line","points":["A","B"],"block":"minecraft:iron_chain[axis=y]"}),
    ] {
        assert!(single(p.clone(), e).is_err())
    }
}

#[test]
fn bounds_are_checked_before_allocating_a_schematic() {
    let e = json!({"type":"line","points":["A","B"]});
    assert!(single(json!({"A":[0,0,0],"B":[500,500,500]}), e.clone())
        .unwrap_err()
        .contains("包围盒"));
    assert!(single(json!({"A":[0,0,0],"B":[30000000,0,0]}), e)
        .unwrap_err()
        .contains("步数"));
}
