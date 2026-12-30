use serde_json::{json, Value};
use svoxel::{build, parse, Directed, Model, Point3D};
const GALLERY: &str = include_str!("../examples/curves.json");
const EAVE: &str = include_str!("../examples/eave_17.json");

fn compile(v: Value) -> Result<Model, String> {
    build(&parse(&v.to_string())?)
}
fn single(points: Value, curve: Value) -> Result<Model, String> {
    compile(json!({
        "schema":"svoxel.frame.v1",
        "points":points,
        "curves":[curve],
        "paths":[{"id":"test","role":"roof","edges":["e1"]}]
    }))
}

#[test]
fn all_six_kinds_share_one_deterministic_lattice() {
    let a = build(&parse(GALLERY).unwrap()).unwrap();
    let b = build(&parse(GALLERY).unwrap()).unwrap();
    assert_eq!(a.size, [71, 15, 37]);
    assert_eq!(a.block_count, 467);
    assert_eq!(a.shared_edges, 1);
    assert_eq!(a.paths.len(), 10);
    assert_eq!(a.paths.iter().filter(|p| p.closed == Some(true)).count(), 3);
    assert_eq!(a.edges.len(), 21);
    assert_eq!(a.mixed_material_visits, 13); // 基线与样例相接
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
    assert_eq!(compile(simple).unwrap().block_count, 23);
}

#[test]
fn smoothness_only_records_the_intended_joints() {
    let mut s = parse(EAVE).unwrap();
    s.points.insert("C3".into(), Point3D(8., 0.01, 0.));
    assert_eq!(build(&s).unwrap().block_count, 23);
    s.paths[0].smooth_at.clear();
    assert_eq!(build(&s).unwrap().block_count, 23);
    s.paths[0].smooth_at = vec!["K".to_string()];
    assert_eq!(build(&s).unwrap().paths[0].smooth_at, ["K"]);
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
    assert_eq!(build(&s).unwrap().paths[0].closed, Some(true));
    s.paths[0].closed = Some(false);
    s.points.insert("K".into(), s.points["J"]);
    s.curves[1].points[0] = "K".to_string();
    assert_eq!(build(&s).unwrap().edges[1].start, "K");
    s.paths[0].edges[1] = "unknown".to_string();
    assert_eq!(build(&s).unwrap().edges[1].references, 0);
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
    // 设计没有声明 closed，实际曲线仍首尾重合。
    assert_eq!(m.paths[4].closed, None);
    assert_eq!(m.edges[12].cells.first(), m.edges[12].cells.last());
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
fn mirrored_slopes_share_the_same_bridges_in_both_directions() {
    fn line(a: [i32; 3], b: [i32; 3]) -> Vec<[i32; 3]> {
        single(
            json!({"A":a,"B":b}),
            json!({"type":"line","points":["A","B"]}),
        )
        .unwrap()
        .edges
        .remove(0)
        .cells
    }
    // 门厅两坡、三轴同时交界的斜天沟、非 45 度的坡线、平移和换向。
    for (dx, dy, dz) in [(7, 7, 0), (5, 5, -5), (9, 3, 5), (3, 9, 0), (6, 4, 2)] {
        for axis in [0, 2] {
            for origin in [[0, 14, 26], [12, -3, -17]] {
                let mut foot = [origin[0] - dx, origin[1] - dy, origin[2] + dz];
                if axis == 2 {
                    foot = [origin[0] + dz, origin[1] - dy, origin[2] - dx];
                }
                let flip = |mut p: [i32; 3]| {
                    p[axis] = 2 * origin[axis] - p[axis];
                    p
                };
                let left = line(foot, origin);
                let right = line(origin, flip(foot));
                assert!(left.iter().copied().map(flip).eq(right.into_iter().rev()));
                assert!(left
                    .iter()
                    .copied()
                    .eq(line(origin, foot).into_iter().rev()));
                assert_eq!(left.len(), (dx + dy + dz.abs() + 1) as usize);
            }
        }
    }
}

#[test]
fn optional_path_metadata_does_not_change_geometry() {
    let mut s = parse(EAVE).unwrap();
    s.curves[1].id = Some("e1".into());
    assert_eq!(build(&s).unwrap().block_count, 23);
    let p = json!({"A":[0,0,0],"B":[1,0,0]});
    assert!(single(p.clone(), json!({"type":"line","points":["A","A2"]})).is_err());
    for e in [
        json!({"type":"line","points":["A","B"],"extra":1}),
        json!({"type":"line","points":["A","B"],"turns":1}),
        json!({"type":"line","points":["A","B"],"block":"minecraft:stone"}),
    ] {
        let m = single(p.clone(), e).unwrap();
        assert_eq!(m.block_count, 2);
        assert_eq!(m.edges[0].block, "minecraft:red_concrete");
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

#[test]
fn tiny_or_long_sweeps_use_the_sampling_budget() {
    for n in [0.0000001_f64, 1025.0] {
        let (z, x) = (n * std::f64::consts::TAU).sin_cos();
        let m = single(
            json!({"O":[0,0,0],"H":[0,7,0],"A":[1,0,0],"B":[x,7,-z]}),
            json!({"type":"helix","points":["A","B"],"axis":["O","H"],"turns":n}),
        )
        .unwrap();
        assert_eq!(m.edges[0].cells.last(), Some(&[1, 7, 0]));
    }
}
