use super::*;
use std::time::{Duration, Instant};
use svoxel::pair::{Material, Pair, Regions, Status};

pub(crate) fn sample() -> Scene {
    Scene::new(Pair {
        info: Regions {
            schema: "svoxel.regions.v1".into(),
            building_id: "demo".into(),
            revision: "1".into(),
            pair_id: "demo@1".into(),
            schematic_sha256: String::new(),
            size: [3, 4, 5],
            schematic_offset: [-12, -9, 17],
            data_version: 3955,
            status: Status::Unassigned,
            levels: vec![],
        },
        palette: vec![
            Material {
                state: "minecraft:air".into(),
                rgb: [0; 3],
            },
            Material {
                state: "minecraft:stone".into(),
                rgb: [110; 3],
            },
        ],
        data: vec![1; 60],
        non_air: 60,
        enhanced: false,
        opening_warning: None,
    })
}

#[test]
fn occupied_cells_keeps_indices_and_order_across_air_pages() {
    let mut pair = sample().pair;
    for size in [0, 1, 255, 256, 257, 511, 1024, 1031] {
        for stride in [1, 7, 255, 256, 513, 1029] {
            pair.data = (0..size)
                .map(|i| if i % stride == 0 { 1 + (i % 2) } else { 0 })
                .collect();
            let expected = pair
                .data
                .iter()
                .copied()
                .enumerate()
                .filter(|&(_, n)| n != 0);
            assert!(pair.occupied_cells().eq(expected));
        }
        pair.data.fill(0);
        assert_eq!(pair.occupied_cells().next(), None);
    }
}

#[test]
fn visible_surfaces_and_pick_ids_agree() {
    let mut s = sample();
    for i in 0..60 {
        assert_eq!(s.pair.index(s.pair.cell(i)), Some(i));
    }
    assert_eq!(s.pair.index([i32::MIN, 0, 0]), None);
    assert_eq!(s.pair.index([i32::MAX, 0, 0]), None);
    for p in [false, true] {
        s.view.perspective = p;
        for a in 0..3 {
            let at = s.range(a).0 + 1;
            s.set_cut(a, at);
            s.view.single = true;
            let m = render::render(&s, 360, 300);
            assert!(m.hit(180, 150).is_some());
            assert!(m.hit(-1, 0).is_none() && m.hit(360, 0).is_none());
            for &n in m.ids.iter().filter(|&&n| n != render::NONE) {
                assert_eq!(s.pair.cell(n as usize)[a], at);
            }
        }
    }
    s.pick(Some(0), false);
    s.pick(Some(59), true);
    assert_eq!(s.selection(), Some(([-12, -9, 17], [-10, -6, 21])));
    s.set_cut(1, -9);
    assert!(s.selection().is_none() && s.picked.is_none());
}

#[test]
fn nearest_of_two_blocks_wins_in_both_projections() {
    for p in [false, true] {
        let mut s = sample();
        s.view.yaw = 0.;
        s.view.pitch = 0.;
        s.view.perspective = p;
        for top in (17..=21).rev() {
            s.set_cut(2, top);
            let img = render::render(&s, 320, 320);
            assert_eq!(s.pair.cell(img.hit(160, 160).unwrap())[2], top);
        }
    }
}

fn var(name: &str) -> PathBuf {
    PathBuf::from(std::env::var_os(name).expect("see workbench/README.md"))
}
fn wait(a: &mut App) {
    let start = Instant::now();
    while a.import.result.is_none() {
        a.import.poll();
        assert!(start.elapsed() < Duration::from_secs(15));
        std::thread::sleep(Duration::from_millis(3));
    }
}
fn paths(stem: &Path) -> [PathBuf; 2] {
    [
        stem.with_extension("schem"),
        stem.with_extension("regions.json"),
    ]
}

#[test]
#[ignore = "requires the v0.3 gallery"]
fn all_gallery_models_render_and_pick_their_original_states() {
    let root = var("SVOXEL_KIT").join("gallery16");
    let mut count = 0;
    for i in 1..=16 {
        let [p, r] = paths(&root.join(format!("{i:02}/{i:02}")));
        let mut s = Scene::new(pair::read(&p, &r).unwrap());
        count += s.pair.non_air;
        for axis in 0..3 {
            let (a, b) = s.range(axis);
            s.set_cut(axis, a + (b - a) / 2);
            s.view.perspective = axis == 2;
            let img = render::render(&s, 500, 380);
            let mut visible = 0;
            for &id in img.ids.iter().filter(|&&n| n != render::NONE) {
                let cell = s.pair.cell(id as usize);
                assert!(s.view.visible(cell));
                assert_ne!(s.pair.at(cell), Some("minecraft:air"));
                visible += 1;
            }
            assert!(visible > 0, "{i} axis {axis}");
        }
    }
    assert_eq!(count, 112526);
}

#[test]
#[ignore = "requires v0.3 pairs and a fresh demo export"]
fn real_import_sequence_and_native_backbuffer() {
    let dir = var("SVOXEL_SHOTS");
    std::fs::create_dir_all(&dir).unwrap();
    let kit = var("SVOXEL_KIT");
    let room = paths(&kit.join("pairs/ready/A/room"));
    let other = paths(&kit.join("pairs/ready/B/room"));
    let gallery = paths(&kit.join("gallery16/07/07"));
    let house = paths(&var("SVOXEL_HOUSE").join("building"));
    let c = Canvas::new(1320, 842).unwrap();
    let mut a = App::default();
    let shot = |a: &mut App, n: &str| {
        a.draw(&c);
        c.save(&dir.join(format!("{n}.png")));
    };
    shot(&mut a, "01-start");
    a.import.choose(1, gallery[1].clone());
    a.action(Action::Load);
    assert!(a.scene.is_none());
    a.import.choose(0, gallery[0].clone());
    wait(&mut a);
    shot(&mut a, "02-pair");
    a.action(Action::Load);
    assert!(a.scene.is_some());
    shot(&mut a, "03-building");
    let before = a.image.pixels.clone();
    a.import.choose(0, room[0].clone());
    a.import.choose(1, room[1].clone());
    a.import.choose(1, other[1].clone());
    // The first check may finish after the last selection. Only the current result counts.
    wait(&mut a);
    assert!(a
        .import
        .result
        .as_ref()
        .unwrap()
        .as_ref()
        .unwrap_err()
        .contains("pair_id"));
    a.action(Action::Load);
    shot(&mut a, "04-mismatch");
    assert_eq!(a.image.pixels, before);
    assert_eq!(a.scene.as_ref().unwrap().pair.info.pair_id, "gallery-07@r1");
    a.import.choose(1, room[1].clone());
    a.action(Action::Cancel);
    a.action(Action::Load);
    assert_eq!(a.scene.as_ref().unwrap().pair.info.pair_id, "gallery-07@r1");
    let tmp = dir.join("snapshot.regions.json");
    std::fs::write(&tmp, std::fs::read(&room[1]).unwrap()).unwrap();
    a.import.choose(0, room[0].clone());
    a.import.choose(1, tmp.clone());
    wait(&mut a);
    std::fs::write(&tmp, std::fs::read(&other[1]).unwrap()).unwrap();
    a.action(Action::Load);
    assert_eq!(
        a.scene.as_ref().unwrap().pair.info.levels[0].regions[0].function,
        "书房"
    );
    std::fs::remove_file(tmp).unwrap();
    a.import.choose(0, house[0].clone());
    a.import.choose(1, house[1].clone());
    wait(&mut a);
    a.action(Action::Load);
    assert_eq!(a.scene.as_ref().unwrap().pair.info.levels.len(), 2);
    a.action(Action::Floor(1));
    a.scene.as_mut().unwrap().view.pitch = 0.79;
    a.draw(&c);
    let i = a
        .image
        .ids
        .iter()
        .enumerate()
        .filter(|&(_, n)| *n != render::NONE)
        .min_by_key(|(i, _)| {
            (i % a.image.w).abs_diff(a.image.w / 2) + (i / a.image.w).abs_diff(a.image.h / 2)
        })
        .unwrap()
        .0;
    let x = a.viewport.0 + (i % a.image.w) as i32;
    let y = a.viewport.1 + (i / a.image.w) as i32;
    a.down(x, y, false);
    a.up(x, y, false);
    assert!(a.scene.as_ref().unwrap().picked.is_some());
    shot(&mut a, "05-zones");
    a.action(Action::Single);
    a.action(Action::Projection(true));
    shot(&mut a, "06-single");
    a.action(Action::Reset);
    let old = a.scene.as_ref().unwrap().view.yaw;
    a.down(x, y, false);
    a.motion(x + 20, y);
    a.up(x + 20, y, false);
    assert_ne!(old, a.scene.as_ref().unwrap().view.yaw);
    a.down(x, y, true);
    a.motion(x + 22, y + 30);
    a.up(x + 22, y + 30, false);
    a.wheel(x, y, 120);
    let s = a.scene.as_ref().unwrap();
    assert_eq!(s.view.pan, [22., 30.]);
    assert!(s.view.zoom > 1.);
}

use crate::editor::{Area, Bounds, Counts, Edit, AIR};

fn celadon() -> Scene {
    let [a, b] = paths(&var("SVOXEL_KIT").join("pairs/unassigned/celadon"));
    Scene::new(pair::read(&a, &b).unwrap())
}
fn stair() -> Bounds {
    Bounds {
        min: [13, 2, 9],
        max: [17, 13, 13],
    }
}
fn patch_path() -> PathBuf {
    var("SVOXEL_KIT").join("cases/celadon/patch.json")
}
fn read_copy(path: &Path) -> Pair {
    pair::read(
        &path.join("building.schem"),
        &path.join("building.regions.json"),
    )
    .unwrap()
}
fn equivalent(a: &Pair, b: &Pair) {
    assert_eq!(a.info.size, b.info.size);
    assert_eq!(a.info.schematic_offset, b.info.schematic_offset);
    for i in 0..a.data.len() {
        let p = a.cell(i);
        assert_eq!(a.at(p), b.at(p), "state differs at {p:?}");
    }
}

#[test]
#[ignore = "requires v0.3 celadon"]
fn celadon_78_commit_discard_undo_redo_and_save() {
    let dir = var("SVOXEL_M2_RESULTS");
    std::fs::create_dir_all(&dir).unwrap();
    let mut s = celadon();
    s.select_area(Area::from_box(stair()).unwrap());
    s.edit.set_lock(true).unwrap();
    s.set_cut(1, 7);
    s.view.pan = [11., 14.];
    let expected = Counts {
        add: 28,
        remove: 46,
        replace: 4,
    };
    assert_eq!(s.patch(&patch_path()).unwrap(), expected);
    assert_eq!(s.pair.non_air, 4982);
    assert!(s.patch(&patch_path()).is_err() && s.history(false).is_err());
    assert!(s.save_as(&dir.join("forbidden")).is_err());
    assert!(s.edit.unlock(0).is_err());
    s.discard().unwrap();
    equivalent(&s.pair, &celadon().pair);
    assert_eq!(s.edit.depths(), (0, 0));
    assert!(!s.edit.unsaved());
    s.patch(&patch_path()).unwrap();
    s.accept().unwrap();
    assert_eq!(s.edit.depths(), (1, 0));
    let path = dir.join("candidate");
    s.save_as(&path).unwrap();
    let edited = read_copy(&path);
    assert!(edited.enhanced);
    assert_eq!(edited.info.status, Status::Unassigned);
    equivalent(&s.pair, &edited);
    let original = celadon();
    let mut count = 0;
    for i in 0..edited.data.len() {
        let p = edited.cell(i);
        if edited.at(p) != original.pair.at(p) {
            assert!(stair().contains(p));
            count += 1;
        }
    }
    assert_eq!(count, 78);
    for y in [7, 13] {
        let states: Vec<_> = (13..=17)
            .flat_map(|x| (9..=13).map(move |z| [x, y, z]))
            .map(|p| edited.at(p).unwrap())
            .collect();
        assert_eq!(states.iter().filter(|&&s| s == AIR).count(), 23);
        assert_eq!(states.iter().filter(|s| s.contains("_stairs[")).count(), 2);
    }
    s.history(false).unwrap();
    equivalent(&s.pair, &original.pair);
    assert!(s.save_as(&path).is_err());
    equivalent(&read_copy(&path), &edited);
    let undo = dir.join("undo");
    s.save_as(&undo).unwrap();
    equivalent(&read_copy(&undo), &original.pair);
    s.history(true).unwrap();
    s.save_as(&dir.join("redo")).unwrap();
    equivalent(&read_copy(&dir.join("redo")), &edited);
    assert_eq!(s.view.limit, 7);
    assert_eq!(s.view.pan, [11., 14.]);
    assert_eq!(s.edit.area.as_ref().unwrap().count(), 300);
    assert_eq!(s.edit.locks.len(), 1);
    assert_ne!(
        edited.info.pair_id,
        read_copy(&dir.join("redo")).info.pair_id
    );
}

#[test]
#[ignore = "requires v0.3 outside fixture"]
fn reject_every_part_of_a_conflicting_batch() {
    let mut s = celadon();
    s.select_area(Area::from_box(stair()).unwrap());
    s.edit.set_lock(true).unwrap();
    let bytes = std::fs::read(var("SVOXEL_KIT").join("protocol/negative_outside.json")).unwrap();
    let negative: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let edits = || serde_json::from_value::<Vec<Edit>>(negative["edits"].clone()).unwrap();
    assert_eq!(edits().len(), 79);
    assert!(s
        .preview(stair(), edits())
        .unwrap_err()
        .contains("[12, 3, 10]"));
    // Enlarging the request is not permission to write outside the protected volume.
    let big = Bounds {
        min: [12, 2, 9],
        max: stair().max,
    };
    assert!(s.preview(big, edits()).unwrap_err().contains("只改范围"));
    let p = edits()[0].at;
    assert_eq!(s.pair.at(p), Some(AIR));
    s.select_area(Area::from_box(Bounds { min: p, max: p }).unwrap());
    s.edit.set_lock(false).unwrap();
    assert!(s.patch(&patch_path()).unwrap_err().contains("保护区"));
    equivalent(&s.pair, &celadon().pair);
    assert_eq!(s.edit.depths(), (0, 0));
    assert!(!s.edit.pending());
}

#[test]
fn six_faces_negative_positions_history_locks_and_rollback() {
    let mut s = sample();
    for k in 0..3 {
        for n in [s.range(k).0 - 1, s.range(k).1 + 1] {
            let mut p = [-11, -8, 18];
            p[k] = n;
            s.select_area(Area::from_box(Bounds { min: p, max: p }).unwrap());
            s.fill_selection("minecraft:oak_log[axis=z]").unwrap();
            assert_eq!(s.pair.at(p), Some("minecraft:oak_log[axis=z]"));
            s.accept().unwrap();
            s.edit.set_lock(false).unwrap();
            assert!(s.history(false).is_err());
            s.edit.unlock(0).unwrap();
            s.history(false).unwrap();
            equivalent(&s.pair, &sample().pair);
            s.history(true).unwrap();
            s.history(false).unwrap();
        }
    }
    let at = [-11, -8, 18];
    let patch = || Edit {
        at,
        before: "minecraft:stone".into(),
        after: AIR.into(),
    };
    let b = Bounds { min: at, max: at };
    assert!(s.preview(b, vec![patch(), patch()]).is_err());
    assert!(s
        .preview(
            b,
            vec![Edit {
                before: AIR.into(),
                ..patch()
            }]
        )
        .is_err());
    assert!(s
        .preview(
            b,
            vec![Edit {
                after: "minecraft:oak_log[axis=q]".into(),
                ..patch()
            }]
        )
        .is_err());
    assert!(serde_json::from_str::<Bounds>(r#"{"min":[0.5,0,0],"max":[1,2,3]}"#).is_err());
    assert!(Bounds {
        min: [i32::MIN, 0, 0],
        max: [i32::MAX, 0, 0]
    }
    .validate()
    .is_err());
    s.preview(b, vec![patch()]).unwrap();
    s.accept().unwrap();
    assert_eq!(s.edit.depths(), (1, 0));
    assert!(s.history(true).is_err());
    assert!(s.pair.at(at) == Some(AIR));
}

#[test]
#[ignore = "requires a two-floor handoff"]
fn irregular_footprints_and_functional_review() {
    let mut s = Scene::new(read_copy(&var("SVOXEL_HOUSE")));
    s.zone(1, Some(0));
    let area = s.region_area(6, 8).unwrap();
    assert_eq!(area.count(), 147 * 3);
    assert!(area.bounds.count() > area.count());
    let [x, z] = s.pair.info.levels[1].void_cells[0];
    assert!(!area.contains([x, 6, z]));
    let [x, z] = s.pair.info.levels[1].regions[0].cells[0];
    assert!(!area.contains([x, 9, z]));
    s.select_area(area);
    s.edit.set_lock(true).unwrap();
    let p = [x, 6, z];
    s.select_area(Area::from_box(Bounds { min: p, max: p }).unwrap());
    s.fill_selection("minecraft:gold_block").unwrap();
    s.accept().unwrap();
    assert_eq!(s.pair.info.status, Status::NeedsReview);
    let dir = var("SVOXEL_M2_RESULTS");
    std::fs::create_dir_all(&dir).unwrap();
    s.save_as(&dir.join("needs_review")).unwrap();
    assert_eq!(
        read_copy(&dir.join("needs_review")).info.status,
        Status::NeedsReview
    );
    s.confirm_zones().unwrap();
    assert_eq!(s.pair.info.status, Status::Ready);
    s.history(false).unwrap();
    assert_eq!(s.pair.info.status, Status::NeedsReview);
    s.history(false).unwrap();
    assert_eq!(s.pair.info.status, Status::Ready);
}

#[test]
fn mesh_refreshes_both_sides_of_signed_chunk_seams() {
    for x in [-16, 0, 16] {
        let mut pair = sample().pair;
        pair.info.schematic_offset = [x - 1, 1, 1];
        let mut s = Scene::new(pair);
        let p = [x, 2, 2];
        s.select_area(Area::from_box(Bounds { min: p, max: p }).unwrap());
        let check = |s: &Scene| {
            assert_eq!(s.mesh.rebuilt, 2);
            assert!(s.mesh.cells().eq(crate::chunks::Mesh::new(&s.pair).cells()));
        };
        s.fill_selection(AIR).unwrap();
        check(&s);
        s.accept().unwrap();
        s.history(false).unwrap();
        check(&s);
        s.history(true).unwrap();
        check(&s);
    }
}

#[test]
fn move_west_plane_east_recomputes_offset_without_changing_count() {
    use std::fs;
    let mut s = sample();
    let edits = (-9..=-6)
        .flat_map(|y| {
            (17..=21).flat_map(move |z| {
                [
                    Edit {
                        at: [-12, y, z],
                        before: "minecraft:stone".into(),
                        after: AIR.into(),
                    },
                    Edit {
                        at: [-9, y, z],
                        before: AIR.into(),
                        after: "minecraft:oak_log[axis=x]".into(),
                    },
                ]
            })
        })
        .collect();
    let b = Bounds {
        min: [-12, -9, 17],
        max: [-9, -6, 21],
    };
    assert_eq!(
        s.preview(b, edits).unwrap(),
        Counts {
            add: 20,
            remove: 20,
            replace: 0
        }
    );
    s.accept().unwrap();
    let d = std::env::temp_dir().join(format!(
        "svx-offset-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&d).unwrap();
    let path = d.join("shifted");
    fs::create_dir(d.join("output")).unwrap();
    fs::create_dir(d.join(".svoxel")).unwrap();
    assert!(s.save_as(&d.join("output/copy")).is_err());
    assert!(s.save_as(&d.join(".svoxel/copy")).is_err());
    assert!(s.edit.unsaved());
    s.save_as(&path).unwrap();
    let saved = read_copy(&path);
    assert_eq!(saved.info.size, [3, 4, 5]);
    assert_eq!(saved.info.schematic_offset, [-11, -9, 17]);
    assert_eq!(saved.non_air, 60);
    assert_eq!(saved.at([-9, -6, 21]), Some("minecraft:oak_log[axis=x]"));
    assert_eq!(saved.at([-12, -9, 17]), None);
    assert!(!s.edit.unsaved());
    s.history(false).unwrap();
    equivalent(&s.pair, &sample().pair);
    assert!(s.edit.unsaved());
    s.history(true).unwrap();
    assert!(!s.edit.unsaved());
    for part in ["building.regions.json", "building.schem"] {
        fs::remove_file(path.join(part)).unwrap();
    }
    for folder in [path, d.join(".svoxel"), d.join("output"), d] {
        fs::remove_dir(folder).unwrap();
    }
}

#[test]
fn uniform_batch_is_all_or_nothing_and_history_branches() {
    let mut s = sample();
    let a = [-12, -9, 17];
    let b = [-10, -6, 21];
    s.select_area(Area::from_box(Bounds { min: b, max: b }).unwrap());
    s.edit.set_lock(false).unwrap();
    s.select_area(Area::from_box(Bounds { min: a, max: b }).unwrap());
    assert!(s
        .fill_selection("minecraft:gold_block")
        .unwrap_err()
        .contains("保护区"));
    equivalent(&s.pair, &sample().pair);
    assert_eq!(s.pair.palette.len(), 2);
    s.edit.unlock(0).unwrap();
    assert_eq!(
        s.fill_selection("minecraft:gold_block").unwrap().replace,
        60
    );
    s.accept().unwrap();
    s.history(false).unwrap();
    s.fill_selection("minecraft:bricks").unwrap();
    s.discard().unwrap();
    assert_eq!(s.edit.depths(), (0, 1));
    s.fill_selection("minecraft:bricks").unwrap();
    s.accept().unwrap();
    assert_eq!(s.edit.depths(), (1, 0));
    assert!(s.history(true).is_err());
    assert_eq!(s.pair.at(a), Some("minecraft:bricks"));
    s.history(false).unwrap();
    equivalent(&s.pair, &sample().pair);
}

#[test]
#[ignore = "requires a two-floor handoff"]
fn window_occupancy_tracks_preview_discard_history_and_saved_grid() {
    let mut s = Scene::new(read_copy(&var("SVOXEL_HOUSE")));
    let p = [0, 2, 11];
    let bounds = Bounds { min: p, max: p };
    s.select_area(Area::from_box(bounds).unwrap());
    let check = |pair: &Pair, occupied: bool| {
        let levels = serde_json::to_value(&pair.info.levels).unwrap();
        let west = levels[0]["boundaries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["id"] == "西")
            .unwrap();
        let at = serde_json::json!(p);
        assert!(west["openings"].as_array().unwrap().contains(&at));
        assert_eq!(
            west["occupied_openings"].as_array().unwrap().contains(&at),
            occupied
        );
        assert_eq!(pair.at(p) == Some("minecraft:glass"), occupied);
    };
    check(&s.pair, false);
    s.fill_selection("minecraft:glass").unwrap();
    check(&s.pair, true);
    s.discard().unwrap();
    check(&s.pair, false);
    s.fill_selection("minecraft:glass").unwrap();
    s.accept().unwrap();
    s.confirm_zones().unwrap();
    check(&s.pair, true);
    let d = var("SVOXEL_M2_RESULTS").join("glass");
    s.save_as(&d).unwrap();
    check(&read_copy(&d), true);
    s.history(false).unwrap();
    s.history(false).unwrap();
    check(&s.pair, false);
    s.history(true).unwrap();
    s.history(true).unwrap();
    check(&s.pair, true);
    s.fill_selection("minecraft:air").unwrap();
    s.accept().unwrap();
    s.confirm_zones().unwrap();
    let d = d.with_file_name("removed-glass");
    s.save_as(&d).unwrap();
    check(&read_copy(&d), false);
}

mod shared {
    use super::*;
    use crate::workspace::{self, Change, Workspace};
    use serde_json::{json, Value};
    struct Case {
        dir: PathBuf,
    }
    impl Case {
        fn new() -> Self {
            Self::from_pair(&sample().pair)
        }
        fn unique_dir() -> PathBuf {
            std::env::temp_dir().join(format!(
                "svx-m3-{}-{}",
                std::process::id(),
                workspace::now()
            ))
        }
        fn blank() -> Self {
            let dir = Self::unique_dir();
            Workspace::create_blank(&dir, None).unwrap();
            Self { dir }
        }
        fn from_pair(pair: &Pair) -> Self {
            let dir = Self::unique_dir();
            Workspace::create(&dir, pair, vec![], None, None).unwrap();
            Self { dir }
        }
        fn open(&self) -> Workspace {
            Workspace::open(&self.dir).unwrap()
        }
        fn ask(&self, mut req: Value) -> Value {
            if req.get("base_rev").is_none()
                && !matches!(
                    req["op"].as_str(),
                    Some("read" | "measure" | "read_geometry" | "open_blank" | "open_pair")
                )
            {
                req["base_rev"] = json!(self.open().head.rev);
            }
            let path = self.dir.join("test.json");
            std::fs::write(&path, serde_json::to_vec(&req).unwrap()).unwrap();
            workspace::run(&self.dir, &path)
        }
        fn preview(&self, rid: &str, x: i32) -> Value {
            let p = [x, -8, 18];
            self.ask(
                json!({"op":"preview","request_id":rid,"box":{"min":p,"max":p},
                "edits":[{"at":p,"before":"minecraft:stone","after":"minecraft:air"}]}),
            )
        }
    }
    impl Drop for Case {
        fn drop(&mut self) {
            // 仅清理本用例独占的新临时目录。
            if self.dir.parent() == Some(std::env::temp_dir().as_path())
                && self
                    .dir
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("svx-m3-")
            {
                let _ = std::fs::remove_dir_all(&self.dir);
            }
        }
    }
    fn at(x: i32) -> Area {
        let p = [x, -8, 18];
        Area::from_box(Bounds { min: p, max: p }).unwrap()
    }
    fn roof_request() -> Value {
        let mut q: Value =
            serde_json::from_str(include_str!("../../examples/workbench/roof.geometry.json"))
                .unwrap();
        q["op"] = json!("preview_geometry");
        q["request_id"] = json!("roof");
        q
    }

    #[test]
    fn local_fields_reject_typos_before_publishing() {
        let c = Case::blank();
        let base = json!({"op":"preview_geometry","request_id":"correct",
            "box":{"min":[0,6,0],"max":[8,6,0]},
            "geometry":{"points":{"A":[0,6,0],"B":[8,6,0]},
              "curves":[{"id":"ab","type":"line","points":["A","B"]}],
              "paths":[{"id":"beam","edges":["ab"],"block":"minecraft:oak_log[axis=x]"}]}});
        for (group, key, value, hint) in [
            (
                "paths",
                "blocks",
                json!("minecraft:oak_log[axis=x]"),
                "paths[i].block",
            ),
            (
                "paths",
                "material",
                json!("minecraft:stone"),
                "paths[i].block",
            ),
            (
                "curves",
                "block",
                json!("minecraft:stone"),
                "paths[i].block",
            ),
            ("curves", "planOnly", json!(true), "plan_only"),
            ("curves", "thickness", json!(2), "thickness"),
        ] {
            let mut q = base.clone();
            q["request_id"] = json!(key);
            q["geometry"]["paths"][0]
                .as_object_mut()
                .unwrap()
                .remove("block");
            q["geometry"][group][0][key] = value;
            let reply = c.ask(q);
            let msg = reply["error"].as_str().unwrap();
            assert_eq!(reply["code"], "INVALID");
            assert!(
                msg.contains(&format!("{group}[0].{key}")) && msg.contains(hint),
                "{msg}"
            );
            assert_eq!(c.open().head.seq, 0);
        }
        assert_eq!(c.ask(base)["diff"]["add"], 9);
    }

    #[test]
    fn geometry_keeps_manual_work_and_replays_the_batch_only() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples/workbench");
        let c = Case::from_pair(&read_copy(&dir));
        c.put([0, 2, 11], AIR, "minecraft:glass");
        let original = c.open().scene(None).unwrap().pair;
        let q = roof_request();
        let p = c.ask(q.clone());
        assert_eq!(
            p["diff"],
            json!({"add":538,"remove":220,"replace":320}),
            "{p}"
        );
        assert_eq!(p, c.ask(q.clone()));
        assert_eq!(c.open().scene(None).unwrap().pair.non_air, 2265);
        let cid = &p["candidate_id"];
        let copy = c.ask(json!({"op":"read_geometry","candidate_id":cid}));
        assert_eq!(copy["geometry"], q["geometry"]);
        assert_eq!(copy["box"], q["box"]);
        assert_eq!(
            c.ask(json!({"op":"commit","request_id":"auto","candidate_id":cid}))["code"],
            "FORBIDDEN"
        );
        c.open()
            .human(Change::Commit(cid.as_str().unwrap().into()))
            .unwrap();
        let latest = c.open().scene(None).unwrap().pair;
        assert_eq!(latest.non_air, 2583);
        assert_eq!(latest.at([0, 2, 11]), Some("minecraft:glass"));
        assert_eq!(latest.at([12, 18, 0]), Some("minecraft:dark_prismarine"));
        assert_eq!(latest.at([7, 12, -1]), Some(AIR));
        assert_eq!(latest.info.status, Status::NeedsReview);
        c.move_top(false).unwrap();
        equivalent(&original, &c.open().scene(None).unwrap().pair);
        c.move_top(true).unwrap();
        equivalent(&latest, &c.open().scene(None).unwrap().pair);
        assert_eq!(c.copies(), 1);
        let step = c.open().info()["undo_id"].clone();
        assert_eq!(
            c.ask(json!({"op":"read_geometry","target_id":step}))["geometry"],
            q["geometry"]
        );
    }

    #[test]
    fn geometry_checks_removed_replaced_and_added_cells_before_publishing() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples/workbench");
        let original = read_copy(&dir);
        for p in [[7, 12, -1], [-1, 12, -1], [12, 18, 0]] {
            let c = Case::from_pair(&original);
            let one = Area::from_box(Bounds { min: p, max: p }).unwrap();
            c.open().human(Change::Protect(one, false)).unwrap();
            let answer = c.ask(roof_request());
            assert_eq!(
                answer["conflicts"][0],
                json!({"at":p,"current":original.at(p).unwrap_or(AIR),"reason":"protected"})
            );
            assert_eq!(answer["conflict_count"], 1);
            assert!(c.open().head.candidate_id.is_none());
            assert_eq!(std::fs::read_dir(c.dir.join("batches")).unwrap().count(), 0);
            equivalent(&original, &c.open().scene(None).unwrap().pair);
        }
        let c = Case::from_pair(&original);
        // 授权只覆盖屋顶下部时，整笔候选仍可预览，AI 不能提交。
        let grant = Area::from_box(Bounds {
            min: [-1, 12, -1],
            max: [25, 17, 20],
        })
        .unwrap();
        c.open().human(Change::Grant(Some(grant))).unwrap();
        let authorized_rev = c.open().head.rev;
        let p = c.ask(roof_request());
        let fail =
            c.ask(json!({"op":"commit","request_id":"narrow","candidate_id":p["candidate_id"]}));
        assert_eq!(fail["conflicts"][0]["reason"], "grant");
        assert_eq!(c.open().head.rev, authorized_rev);
        assert_eq!(c.open().info()["candidate_id"], p["candidate_id"]);
    }

    #[test]
    fn geometry_rejects_ambiguous_removal_stale_input_and_truncation() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples/workbench");
        let c = Case::from_pair(&read_copy(&dir));
        let mut invalid = Vec::new();
        for (path, value, code) in [
            ("/box/max/1", json!(17), "OUTSIDE"),
            ("/clear", json!([]), "CONFLICT"),
            ("/clear/0/states/0", json!("minecraft:unknown"), "CONFLICT"),
            ("/clear/0/states/0", json!(AIR), "INVALID"),
            ("/clear/0/box/min/0", json!(-2), "OUTSIDE"),
            ("/geometry/paths/0/edges/0", json!("missing"), "INVALID"),
        ] {
            let mut cmd = roof_request();
            *cmd.pointer_mut(path).unwrap() = value;
            invalid.push((cmd, code));
        }
        let mut cmd = roof_request();
        cmd["geometry"]["floors"] = json!([]);
        invalid.push((cmd, "INVALID"));
        let mut cmd = roof_request();
        cmd["edits"] = json!([]);
        invalid.push((cmd, "BAD_REQUEST"));
        for (i, (mut cmd, code)) in invalid.into_iter().enumerate() {
            cmd["request_id"] = json!(format!("bad-{i}"));
            let reply = c.ask(cmd);
            assert_eq!(reply["code"], code, "{i} {reply}");
            assert_eq!(c.open().head.seq, 0);
        }
        c.put([12, 18, 0], AIR, "minecraft:glass");
        let mut cmd = roof_request();
        cmd["base_rev"] = json!(0);
        assert_eq!(c.ask(cmd)["code"], "STALE");
        let mut cmd = roof_request();
        cmd["request_id"] = json!("reread");
        assert_eq!(c.ask(cmd)["conflicts"][0]["reason"], "occupied");
        assert_eq!(c.open().head.rev, 1);
        assert!(c.open().head.candidate_id.is_none());
    }

    #[test]
    fn blank_supports_pavilion_and_undo_to_empty_without_placeholders() {
        let c = Case::blank();
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../examples/workbench/pavilion.geometry.json");
        let (bounds, source) = workspace::open_piece(&path).unwrap();
        c.open().human(Change::Geometry(bounds, source)).unwrap();
        let cid = c.open().head.candidate_id.unwrap();
        assert_eq!(c.open().info()["candidate_actor"], "human");
        c.open().human(Change::Commit(cid)).unwrap();
        let pair = c.open().scene(None).unwrap().pair;
        assert_eq!(pair.non_air, 804);
        assert_eq!(pair.info.status, Status::Unassigned);
        for x in [-5, 5] {
            for z in [-5, 5] {
                assert_eq!(
                    pair.at([x, 2, z]),
                    Some("minecraft:stripped_dark_oak_log[axis=y]")
                );
            }
        }
        let (bounds, source) = workspace::open_piece(&path).unwrap();
        assert_eq!(
            c.open()
                .human(Change::Geometry(bounds, source))
                .unwrap_err()
                .code,
            "NO_CHANGE"
        );
        c.move_top(false).unwrap();
        let blank = c.open().scene(None).unwrap().pair;
        assert_eq!(blank.non_air, 0);
        assert!(blank.save_copy(&c.dir.join("empty")).is_err());
        c.move_top(true).unwrap();
        equivalent(&pair, &c.open().scene(None).unwrap().pair);
    }

    #[test]
    fn first_geometry_does_not_include_a_distant_origin() {
        let c = Case::blank();
        let p = c.ask(json!({"op":"preview_geometry","request_id":"far",
            "box":{"min":[1024,7,-2000],"max":[1027,7,-2000]},
            "geometry":{"points":{"A":[1024,7,-2000],"B":[1027,7,-2000]},
                "curves":[{"id":"beam","type":"line","points":["A","B"]}]}}));
        assert_eq!(p["diff"]["add"], 4, "{p}");
        c.open()
            .human(Change::Commit(p["candidate_id"].as_str().unwrap().into()))
            .unwrap();
        let result = c.open().scene(None).unwrap().pair;
        assert_eq!(result.info.schematic_offset, [1024, 7, -2000]);
        assert_eq!(result.info.size, [4, 1, 1]);
        let dest = c.dir.join("isolated");
        result.save_copy(&dest).unwrap();
        equivalent(&result, &read_copy(&dest));
    }

    #[test]
    fn bundled_house_matches_both_quick_start_examples() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples/workbench");
        let mut house = Scene::new(read_copy(&folder));
        let levels = &house.pair.info.levels;
        assert_eq!(levels.len(), 2);
        assert_eq!(levels.iter().map(|l| l.regions.len()).sum::<usize>(), 8);
        assert_eq!(house.pair.non_air, 2264);
        let c = Case::from_pair(&house.pair);

        // 教程提供两条独立操作路径，两种格式应在同一个窗洞补上同一格玻璃。
        house.patch(&folder.join("window.patch.json")).unwrap();
        house.accept().unwrap();
        assert_eq!(house.pair.at([0, 2, 11]), Some("minecraft:glass"));
        assert_eq!(house.pair.non_air, 2265);
        let before = workspace::run(&c.dir, &folder.join("read.json"));
        assert_eq!(before["cells"][0]["state"], "minecraft:air");
        let p = workspace::run(&c.dir, &folder.join("window.preview.json"));
        assert_eq!(p["ok"], true, "{p}");
        assert_eq!(p["diff"], json!({"add":1,"remove":0,"replace":0}));
        let mut query: Value =
            serde_json::from_slice(&std::fs::read(folder.join("read.json")).unwrap()).unwrap();
        query["candidate_id"] = p["candidate_id"].clone();
        let after = c.ask(query);
        assert_eq!(after["cells"][0]["state"], "minecraft:glass");
        assert_eq!(after["committed_non_air"], 2264);
        assert_eq!(after["non_air"], 2265);
    }
    #[test]
    fn verification_reports_grant_and_candidate_without_advancing_the_revision() {
        let c = Case::new();
        c.open().human(Change::Grant(Some(at(-11)))).unwrap();
        let candidate = c.preview("scoped-preview", -11);
        assert_eq!(candidate["ok"], true);
        let original = std::fs::read(c.dir.join("state.json")).unwrap();
        let reply = workspace::connect(&c.dir, &c.open().head.workspace_id);
        assert_eq!(reply["connection"], "verified_once");
        assert_eq!(reply["access"], "scoped");
        assert_eq!(reply["grant"], json!(at(-11)));
        assert!(reply["candidate_id"].is_string());
        assert_eq!(reply["candidate_id"], candidate["candidate_id"]);
        assert_eq!(reply["diff"], candidate["diff"]);
        assert_eq!(std::fs::read(c.dir.join("state.json")).unwrap(), original);
    }
    #[test]
    fn delegated_commit_is_bounded_and_actor_specific() {
        let c = Case::new();
        c.open().human(Change::Grant(Some(at(-11)))).unwrap();
        let p = c.preview("outside", -12);
        assert_eq!(p["ok"], true);
        let bad = c.ask(
            json!({"op":"commit","request_id":"outside-commit","candidate_id":p["candidate_id"]}),
        );
        assert_eq!(bad["conflicts"][0]["reason"], "grant");
        assert_eq!(c.open().head.seq, 2);
        c.open()
            .human(Change::Discard(p["candidate_id"].as_str().unwrap().into()))
            .unwrap();
        let p = c.preview("allowed", -11);
        let ok =
            c.ask(json!({"op":"commit","request_id":"commit","candidate_id":p["candidate_id"]}));
        assert_eq!(ok["committed_non_air"], 59);
        let id = &ok["undo_id"];
        let undo = c.ask(json!({"op":"undo","request_id":"undo","target_id":id}));
        assert_eq!(undo["committed_non_air"], 60);
        assert_eq!(undo["last_diff"]["add"], 1);
        assert_eq!(
            c.ask(json!({"op":"redo","request_id":"redo","target_id":id}))["committed_non_air"],
            59
        );
        c.open().human(Change::Protect(at(-11), false)).unwrap();
        assert_eq!(
            c.ask(json!({"op":"undo","request_id":"protected","target_id":id}))["code"],
            "CONFLICT"
        );
        c.open().human(Change::Unlock(0)).unwrap();
        c.open().human(Change::Grant(None)).unwrap();
        assert_eq!(
            c.ask(json!({"op":"undo","request_id":"revoked","target_id":id}))["code"],
            "FORBIDDEN"
        );
        assert_eq!(c.open().book.committed, 59);
    }
    #[test]
    fn same_revision_cannot_approve_a_replaced_candidate() {
        let c = Case::new();
        let first = c.preview("a", -11);
        let stale = c.open();
        let rejected = c.preview("occupied", -12);
        assert_eq!(rejected["code"], "PENDING");
        let id = first["candidate_id"].as_str().unwrap();
        c.ask(json!({"op":"discard","request_id":"leave","candidate_id":id}));
        assert_eq!(c.preview("occupied", -12), rejected);
        assert_eq!(c.open().head.seq, 2);
        let next = c.preview("b", -12);
        assert_eq!(
            stale.human(Change::Commit(id.into())).unwrap_err().code,
            "STALE"
        );
        assert_eq!(
            std::fs::read_dir(c.dir.join("revisions")).unwrap().count(),
            1
        );
        assert_eq!(std::fs::read_dir(c.dir.join("batches")).unwrap().count(), 2);
        assert_eq!(c.open().info()["candidate_id"], next["candidate_id"]);
        assert_eq!(c.open().head.rev, 0);
        let file = c
            .dir
            .join("batches")
            .join(next["candidate_id"].as_str().unwrap());
        std::fs::write(file, b"{}").unwrap();
        assert_eq!(
            c.open()
                .human(Change::Commit(
                    next["candidate_id"].as_str().unwrap().into()
                ))
                .unwrap_err()
                .code,
            "DAMAGED"
        );
        assert_eq!(c.open().book.committed, 60);
    }
    #[test]
    fn human_candidate_is_not_discardable_by_request() {
        let c = Case::new();
        let mut s = c.open().scene(None).unwrap();
        s.select_area(at(-10));
        let (bounds, edits) = s.fill_edits("minecraft:gold_block").unwrap();
        c.open().human(Change::Preview(bounds, edits)).unwrap();
        let id = c.open().head.candidate_id.unwrap();
        assert_eq!(
            c.ask(json!({"op":"discard","request_id":"wrong-owner","candidate_id":id}))["code"],
            "FORBIDDEN"
        );
        c.open().human(Change::Commit(id)).unwrap();
        let req = json!({"op":"read","box":bounds});
        assert_eq!(c.ask(req)["cells"][0]["state"], "minecraft:gold_block");
        assert_eq!(
            c.ask(json!({"op":"read","workspace_id":"wrong"}))["code"],
            "WORKSPACE"
        );
    }

    #[test]
    fn unrelated_fields_never_create_candidates_or_reserve_request_ids() {
        let c = Case::new();
        let edit = json!({"at":[-11,-8,18],"before":"minecraft:stone","after":"minecraft:stone"});
        for mut cmd in [
            json!({"op":"preview","candidate_id":"bogus","box":at(-11).bounds,"edits":[edit]}),
            json!({"op":"read","edits":[edit]}),
            json!({"op":"measure","clear":[]}),
            json!({"op":"discard","mode":"protect"}),
            json!({"op":"read_geometry","box":at(-11).bounds}),
            json!({"op":"export_pair","target_id":"wrong"}),
            json!({"op":"open_blank","schematic":"stray"}),
            json!({"op":"read","mode":"protect"}),
        ] {
            cmd["request_id"] = json!("same");
            let reply = c.ask(cmd);
            assert_eq!(reply["code"], "BAD_REQUEST", "{reply}");
        }
        assert_eq!(c.ask(json!({"op":"read","base_rev":0}))["ok"], true);
        assert_eq!(c.ask(json!({"op":"read","base_rev":1}))["code"], "STALE");
        let same = json!({"op":"preview","request_id":"same","box":at(-11).bounds,"edits":[edit]});
        assert_eq!(c.ask(same.clone())["code"], "NO_CHANGE");
        assert_eq!(c.ask(same)["code"], "NO_CHANGE");
        assert_eq!(c.open().head.seq, 0);
        assert_eq!(c.preview("real", -11)["ok"], true);
    }

    #[test]
    fn temporary_and_persistent_windows_locks_preserve_request_identity() {
        use std::os::windows::fs::OpenOptionsExt;
        let c = Case::new();
        let hold = || {
            std::fs::OpenOptions::new()
                .read(true)
                .share_mode(1)
                .open(c.dir.join("state.json"))
                .unwrap()
        };
        let lock = hold();
        let busy = c.preview("locked", -11);
        assert!(
            matches!(busy["code"].as_str(), Some("IO" | "BUSY")),
            "{busy}"
        );
        assert!(busy["error"].as_str().unwrap().contains("state.json"));
        drop(lock);
        assert_eq!(c.open().head.seq, 0);
        let lock = hold();
        let done = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(40));
            drop(lock);
        });
        let result = c.preview("locked", -11);
        done.join().unwrap();
        assert_eq!(result["ok"], true, "{result}");
        assert_eq!(c.preview("locked", -11), result);
        assert_eq!(c.open().head.seq, 1);
    }

    #[test]
    fn rejected_requests_share_bounded_pages_and_replay_after_restart() {
        let c = Case::blank();
        let stale = |i| json!({"op":"discard","base_rev":4,"request_id":format!("stale-{i}"),"candidate_id":"x"});
        let replies: Vec<_> = (0..192).map(|i| c.ask(stale(i))).collect();
        assert!(replies.iter().all(|r| r["code"] == "STALE"));
        let dir = c.dir.join("receipts");
        let pages: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        assert!(pages.len() <= 16);
        assert_eq!(c.open().head.seq, 0);
        for (i, expected) in replies.iter().enumerate() {
            assert_eq!(c.ask(stale(i)), *expected);
        }
        let mut changed = stale(1);
        changed["base_rev"] = json!(0);
        assert_eq!(c.ask(changed)["code"], "REQUEST_REUSED");
        let path = &pages[0];
        let raw = std::fs::read(path).unwrap();
        std::fs::write(path, b"broken").unwrap();
        assert!((0..192).any(|i| c.ask(stale(i))["code"] == "DAMAGED"));
        assert_eq!(std::fs::read(path).unwrap(), b"broken");
        std::fs::write(path, &raw[..raw.len() - 1]).unwrap();
        assert!((0..192).any(|i| c.ask(stale(i))["code"] == "DAMAGED"));
        std::fs::remove_file(path).unwrap();
        assert!((0..192).any(|i| c.ask(stale(i))["code"] == "DAMAGED"));
        assert!(!path.exists());
        std::fs::write(path, raw).unwrap();
        std::fs::remove_file(c.dir.join("rejections.json")).unwrap();
        assert_eq!(c.ask(stale(193))["code"], "DAMAGED");
        assert_eq!(c.open().head.seq, 0);
    }

    #[test]
    fn refusal_page_overflow_keeps_both_generations_addressable() {
        let c = Case::blank();
        let ids: Vec<_> = (0..)
            .map(|i| format!("overflow-{i}"))
            .filter(|s| svoxel::sha256(s.as_bytes()).starts_with('0'))
            .take(65)
            .collect();
        let req =
            |id: &str| json!({"op":"discard","base_rev":1,"request_id":id,"candidate_id":"x"});
        for id in &ids {
            assert_eq!(c.ask(req(id))["code"], "STALE");
        }
        assert_eq!(
            std::fs::read_dir(c.dir.join("receipts")).unwrap().count(),
            2
        );
        for id in &ids {
            let mut request = req(id);
            request["base_rev"] = json!(0);
            assert_eq!(c.ask(request)["code"], "REQUEST_REUSED");
        }
    }

    #[test]
    fn invalid_writes_are_replayed_and_reads_never_reserve_ids() {
        let c = Case::new();
        let bad = json!({"op":"preview","request_id":"bad","box":at(-11).bounds,
            "edits":[{"at":[-11,-8,18],"before":"minecraft:stone","after":"minecraft:oak_log[axis=q]"}]});
        let failure = c.ask(bad.clone());
        assert_eq!(failure["code"], "INVALID");
        assert_eq!(c.preview("bad", -11)["code"], "REQUEST_REUSED");
        assert_eq!(
            c.ask(json!({"op":"read","request_id":"fresh","candidate_id":"missing"}))["code"],
            "CANDIDATE"
        );
        assert_eq!(c.ask(json!({"op":"measure","request_id":"fresh","box":{"min":[0,0,0],"max":[1024,0,1023]}}))["code"],"LIMIT");
        assert_eq!(c.open().head.seq, 0);
        let p = c.preview("fresh", -11);
        assert_eq!(p["ok"], true);
        assert_eq!(c.ask(bad), failure);
        assert_eq!(c.open().head.seq, 1);
        let path = c.dir.join("huge.json");
        std::fs::File::create(&path)
            .unwrap()
            .set_len((16 << 20) + 1)
            .unwrap();
        assert_eq!(workspace::run(&c.dir, &path)["code"], "LIMIT");
        assert_eq!(
            workspace::run(&c.dir, &c.dir.join("missing.json"))["code"],
            "IO"
        );
    }

    #[test]
    fn successful_replays_cannot_cross_workspaces_or_recreate_dropped_previews() {
        let a = Case::new();
        let b = Case::new();
        let path = |c: &Case| c.dir.join("receipts").join(svoxel::sha256(b"same"));
        for c in [&a, &b] {
            let p = c.preview("same", -11);
            assert_eq!(
                c.ask(json!({"op":"discard","request_id":"d","candidate_id":p["candidate_id"]}))
                    ["ok"],
                true
            );
            assert_eq!(c.preview("same", -11), p);
        }
        std::fs::copy(path(&a), path(&b)).unwrap();
        assert_eq!(b.preview("same", -11)["code"], "DAMAGED");
        std::fs::remove_file(path(&b)).unwrap();
        assert_eq!(b.preview("same", -11)["code"], "DAMAGED");
        assert_eq!(b.preview("same", -10)["code"], "REQUEST_REUSED");
        assert_eq!(b.open().head.seq, 2);
        assert!(b.open().head.candidate_id.is_none());
    }

    #[test]
    fn a_missing_export_receipt_replays_the_bound_pair_only() {
        let a = Case::new();
        let b = Case::new();
        let parent = Case::unique_dir();
        std::fs::create_dir(&parent).unwrap();
        let r = json!({"op":"export_pair","request_id":"save","parent":parent});
        let path = |c: &Case| c.dir.join("receipts").join(svoxel::sha256(b"save"));
        let saved = a.ask(r.clone());
        let other = b.ask(r.clone());
        assert_eq!(saved["ok"], true);
        assert_ne!(saved["destination"], other["destination"]);
        std::fs::copy(path(&b), path(&a)).unwrap();
        assert_eq!(a.ask(r.clone())["code"], "DAMAGED");
        std::fs::remove_file(path(&a)).unwrap();
        assert_eq!(a.ask(r), saved);
        assert_eq!(std::fs::read_dir(&parent).unwrap().count(), 2);
        for record in [saved, other] {
            let dir = PathBuf::from(record["destination"].as_str().unwrap());
            assert_eq!(dir.parent().unwrap(), parent.canonicalize().unwrap());
            for name in ["building.schem", "building.regions.json"] {
                std::fs::remove_file(dir.join(name)).unwrap();
            }
            std::fs::remove_dir(dir).unwrap();
        }
        std::fs::remove_dir(parent).unwrap();
    }

    #[test]
    fn register_recovery_accepts_only_the_committed_generation() {
        let c = Case::new();
        let reg = c.dir.join("rejections.json");
        let next = c.dir.join(".rejections.next");
        let seal = c.dir.join("rejections.head");
        let old = std::fs::read(&reg).unwrap();
        let prior = std::fs::read(&seal).unwrap();
        let p = c.preview("kept", -11);
        let rejected = c.preview("other", -10);
        assert_eq!(rejected["code"], "PENDING");
        let committed = std::fs::read(&reg).unwrap();
        let anchor = std::fs::read(&seal).unwrap();
        assert_eq!(
            c.ask(json!({"op":"discard","candidate_id":p["candidate_id"],"request_id":"drop"}))
                ["ok"],
            true
        );
        std::fs::write(&reg, &old).unwrap();
        assert_eq!(c.preview("other", -10)["code"], "DAMAGED");
        assert_eq!(c.open().head.seq, 2);
        // 提交点尚未切换，清理未提交的新表。
        std::fs::write(&seal, prior).unwrap();
        std::fs::write(&next, &committed).unwrap();
        c.open();
        assert_eq!(std::fs::read(&reg).unwrap(), old);
        assert!(!next.exists());
        // 已切换，安装新表后必须得到先前拒绝。
        std::fs::write(&next, &committed).unwrap();
        std::fs::write(&seal, anchor).unwrap();
        assert_eq!(c.preview("other", -10), rejected);
        assert!(!next.exists());
        assert_eq!(c.open().head.seq, 2);
    }

    #[test]
    fn failed_initialization_preserves_empty_and_occupied_targets() {
        let dir = Case::unique_dir();
        let mut other = sample().pair;
        other.non_air += 1;
        let f = Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples/workbench");
        let s = std::fs::read(f.join("building.schem")).unwrap();
        let r = std::fs::read(f.join("building.regions.json")).unwrap();
        assert!(Workspace::create(&dir, &other, vec![], Some((&s, &r)), None).is_err());
        assert!(!dir.exists());
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("keep"), b"user").unwrap();
        assert_eq!(
            Workspace::create_blank(&dir, None).unwrap_err().code,
            "EXISTS"
        );
        assert_eq!(std::fs::read(dir.join("keep")).unwrap(), b"user");
        std::fs::remove_file(dir.join("keep")).unwrap();
        Workspace::create_blank(&dir, None).unwrap();
        let c = Case { dir };
        assert_eq!(c.open().head.seq, 0);
    }
    #[test]
    fn archived_discards_preserve_replies_and_undo_branches() {
        let c = Case::new();
        c.put([-12, -8, 18], "minecraft:stone", "minecraft:glass");
        let first = c.open().info()["undo_id"].as_str().unwrap().to_owned();
        c.put([-10, -8, 18], "minecraft:stone", "minecraft:bricks");
        let second = c.open().info()["undo_id"].as_str().unwrap().to_owned();
        c.open()
            .human(Change::History(false, second.clone()))
            .unwrap();
        let mut replies = Vec::new();
        for i in 0..=workspace::archive::GROUP {
            let p = c.preview(&format!("try-{i}"), -11);
            let req = json!({"op":"discard","request_id":format!("drop-{i}"),"candidate_id":p["candidate_id"]});
            let answer = c.ask(req.clone());
            assert_eq!(answer["ok"], true, "{answer}");
            replies.push((p, req, answer));
        }
        let current = c.open().head.seq;
        assert_eq!(std::fs::read_dir(c.dir.join("batches")).unwrap().count(), 3);
        for (i, (p, q, a)) in replies.iter().enumerate() {
            assert_eq!(c.preview(&format!("try-{i}"), -11), *p);
            assert_eq!(c.ask(q.clone()), *a);
        }
        assert_eq!(c.preview("try-0", -12)["code"], "REQUEST_REUSED");
        assert_eq!(current, c.open().head.seq);
        c.open()
            .human(Change::History(true, second.clone()))
            .unwrap();
        assert_eq!(
            c.open().scene(None).unwrap().pair.at([-10, -8, 18]),
            Some("minecraft:bricks")
        );
        for id in [second, first] {
            c.open().human(Change::History(false, id)).unwrap();
        }
        equivalent(&c.open().scene(None).unwrap().pair, &sample().pair);
        let pack = std::fs::read_dir(c.dir.join("receipts"))
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .find(|p| p.extension().is_some_and(|ext| ext == "zip"))
            .unwrap();
        std::fs::write(pack, b"broken").unwrap();
        let seq = c.open().head.seq;
        assert_eq!(c.ask(replies[0].1.clone())["code"], "DAMAGED");
        assert_eq!(c.open().head.seq, seq);
    }

    #[test]
    fn failed_archive_keeps_loose_records_and_allows_next_preview() {
        let c = Case::new();
        let first = c.preview("before-archive", -11);
        let mut last = first.clone();
        for i in 0..workspace::archive::GROUP {
            if i > 0 {
                last = c.preview(&format!("propose-{i}"), -11);
            }
            assert_eq!(c.ask(json!({"op":"discard","request_id":format!("discard-{i}"),"candidate_id":last["candidate_id"]}))["ok"],true);
        }
        let initial = c
            .dir
            .join("batches")
            .join(first["candidate_id"].as_str().unwrap());
        let copy = std::fs::read(&initial).unwrap();
        std::fs::write(&initial, b"damaged-test-record").unwrap();
        let p = c.preview("new-after-failure", -11);
        assert_eq!(p["ok"], true);
        assert_eq!(
            std::fs::read_dir(c.dir.join("batches")).unwrap().count(),
            workspace::archive::GROUP + 1
        );
        assert_eq!(std::fs::read(&initial).unwrap(), b"damaged-test-record");
        std::fs::write(initial, copy).unwrap();
        assert_eq!(c.preview("before-archive", -11), first);
        assert_eq!(
            c.open().head.candidate_id.as_deref(),
            p["candidate_id"].as_str()
        );
    }
    #[test]
    fn compact_history_rejects_legacy_arrays_and_supports_branching() {
        let c = Case::new();
        let mut legacy = vec![];
        for x in [-12, -11, -10] {
            let p = c.preview(&format!("first{x}"), x);
            c.open()
                .human(Change::Commit(p["candidate_id"].as_str().unwrap().into()))
                .unwrap();
            legacy.push(c.open().book.undo.last().unwrap().clone());
        }
        let event = c.dir.join("events").join(c.open().head.record);
        let mut data: Value = serde_json::from_slice(&std::fs::read(&event).unwrap()).unwrap();
        assert_eq!(data["undo"]["depth"], 3);
        // 格式隔离。旧历史数组不再隐式转换或覆盖本工作区。
        let original = std::fs::read(&event).unwrap();
        data["undo"] = json!(legacy);
        std::fs::write(&event, serde_json::to_vec(&data).unwrap()).unwrap();
        assert_eq!(c.ask(json!({"op":"read"}))["code"], "DAMAGED");
        std::fs::write(&event, &original).unwrap();
        for cycle in 0..2 {
            for count in 1..=3 {
                let w = c.open();
                let id = w.book.undo.last().unwrap().id.clone();
                w.human(Change::History(false, id)).unwrap();
                let latest = c.open();
                assert_eq!(latest.book.committed, 57 + count);
                assert_eq!(latest.book.redo.len(), count);
            }
            assert!(c.open().book.undo.last().is_none());
            for count in 1..=3 {
                let w = c.open();
                let id = w.book.redo.last().unwrap().id.clone();
                w.human(Change::History(true, id)).unwrap();
                assert_eq!(c.open().book.committed, 60 - count);
                assert_eq!(c.open().book.undo.len(), count);
            }
            assert_eq!(std::fs::read(&event).unwrap(), original);
            assert_eq!(c.open().head.rev, 9 + 6 * cycle);
        }
        let w = c.open();
        w.human(Change::History(
            false,
            w.book.undo.last().unwrap().id.clone(),
        ))
        .unwrap();
        let p = c.preview("branch", -10);
        c.open()
            .human(Change::Commit(p["candidate_id"].as_str().unwrap().into()))
            .unwrap();
        assert_eq!(c.open().book.redo.len(), 0);
        assert_eq!(c.open().book.undo.len(), 3);
    }

    #[test]
    fn failed_publication_reclaims_only_its_own_staged_data() {
        use std::os::windows::fs::OpenOptionsExt;
        let c = Case::new();
        let count = |d: &str| std::fs::read_dir(c.dir.join(d)).unwrap().count();
        let w = c.open();
        let view = || [count("batches"), count("revisions"), count("events")];
        let block = || {
            std::fs::OpenOptions::new()
                .read(true)
                .share_mode(1)
                .open(c.dir.join("state.json"))
                .unwrap()
        };
        let lock = block();
        let bounds = at(-11).bounds;
        let edits = serde_json::from_value(
            json!([{"at":bounds.min,"before":"minecraft:stone","after":"minecraft:air"}]),
        )
        .unwrap();
        assert_eq!(
            w.human(Change::Preview(bounds, edits)).unwrap_err().code,
            "IO"
        );
        assert_eq!(view(), [0, 1, 1]);
        drop(lock);
        let p = c.preview("again", -11);
        let id = p["candidate_id"].as_str().unwrap().to_owned();
        let lock = block();
        assert_eq!(
            c.open().human(Change::Commit(id.clone())).unwrap_err().code,
            "IO"
        );
        assert_eq!(view(), [1, 1, 2]);
        assert_eq!(c.open().head.candidate_id.as_deref(), Some(id.as_str()));
        drop(lock);
        c.open().human(Change::Commit(id)).unwrap();
        assert_eq!(view(), [1, 1, 3]);
    }
    #[test]
    fn pending_revocation_and_restart_keep_approved_snapshot() {
        let c = Case::new();
        c.open().human(Change::Grant(Some(at(-11)))).unwrap();
        let p = c.preview("preview", -11);
        c.open().human(Change::Grant(None)).unwrap();
        assert_eq!(
            c.ask(json!({"op":"commit","request_id":"late","candidate_id":p["candidate_id"]}))
                ["code"],
            "FORBIDDEN"
        );
        let w = c.open();
        assert_eq!(w.scene(None).unwrap().pair.non_air, 60);
        assert_eq!(
            w.scene(w.head.candidate_id.as_deref())
                .unwrap()
                .pair
                .non_air,
            59
        );
        assert_eq!(w.head.rev, 2);
    }

    impl Case {
        fn put(&self, xyz: [i32; 3], before: &str, after: &str) -> String {
            let e = Edit {
                at: xyz,
                before: before.into(),
                after: after.into(),
            };
            self.open()
                .human(Change::Preview(Bounds { min: xyz, max: xyz }, vec![e]))
                .unwrap();
            let w = self.open();
            let id = w.head.candidate_id.clone().unwrap();
            w.human(Change::Commit(id.clone())).unwrap();
            id
        }
        fn move_top(&self, redo: bool) -> workspace::Result<()> {
            let w = self.open();
            let history = if redo { &w.book.redo } else { &w.book.undo };
            w.human(Change::History(redo, history.last().unwrap().id.clone()))
        }
        fn copies(&self) -> usize {
            std::fs::read_dir(self.dir.join("revisions"))
                .unwrap()
                .count()
        }
    }

    #[test]
    fn replay_tracks_model_coordinates_cropping_materials_and_branch() {
        let c = Case::new();
        let extra = [-16, -12, 17];
        c.put(extra, AIR, "minecraft:oak_log[axis=z]");
        let first = c.open().scene(None).unwrap().pair;
        assert_eq!(first.info.schematic_offset, extra);
        assert_eq!(first.at(extra), Some("minecraft:oak_log[axis=z]"));
        let initial_id = first.info.pair_id.clone();
        c.put(extra, "minecraft:oak_log[axis=z]", "minecraft:glass");
        c.put(extra, "minecraft:glass", AIR);
        let w = c.open();
        assert_eq!(c.copies(), 1);
        let trimmed = w.scene(None).unwrap().pair;
        equivalent(&trimmed, &sample().pair);
        assert_eq!(trimmed.palette.len(), 2);
        assert_ne!(initial_id, trimmed.info.pair_id);
        let dest = c.dir.join("saved");
        w.export(&dest).unwrap();
        equivalent(&trimmed, &read_copy(&dest));
        c.move_top(false).unwrap();
        c.move_top(false).unwrap();
        let restored = c.open().scene(None).unwrap().pair;
        assert_eq!(restored.info.pair_id, initial_id);
        equivalent(&restored, &first);
        c.put(extra, "minecraft:oak_log[axis=z]", "minecraft:gold_block");
        let w = c.open();
        assert_eq!(w.book.redo.len(), 0);
        assert_eq!(
            w.scene(None).unwrap().pair.at(extra),
            Some("minecraft:gold_block")
        );
    }

    #[test]
    fn corrupt_delta_rejects_read_export_and_history_without_advancing() {
        let c = Case::new();
        let p = at(-11).bounds.min;
        let id = c.put(p, "minecraft:stone", "minecraft:gold_block");
        c.put(p, "minecraft:gold_block", "minecraft:glass");
        let file = c.dir.join("batches").join(id);
        let bytes = std::fs::read(&file).unwrap();
        let state = || std::fs::read(c.dir.join("state.json")).unwrap();
        let prior = state();
        std::fs::write(&file, b"{}").unwrap();
        assert_eq!(c.ask(json!({"op":"read","base_rev":2}))["code"], "DAMAGED");
        assert_eq!(c.move_top(false).unwrap_err().code, "DAMAGED");
        let out = c.dir.join("invalid");
        assert_eq!(c.open().export(&out).unwrap_err().code, "DAMAGED");
        assert!(!out.exists());
        assert_eq!(state(), prior);
        std::fs::write(&file, bytes).unwrap();
        assert_eq!(
            c.open().scene(None).unwrap().pair.at(p),
            Some("minecraft:glass")
        );
        let record = c.dir.join("events").join(c.open().head.record);
        let mut v: Value = serde_json::from_slice(&std::fs::read(&record).unwrap()).unwrap();
        v["undo"]["step"]["actor"] = json!("ai");
        std::fs::write(record, serde_json::to_vec(&v).unwrap()).unwrap();
        assert_eq!(c.ask(json!({"op":"read","base_rev":2}))["code"], "DAMAGED");
        assert_eq!(state(), prior);
    }

    #[test]
    fn checkpoint_publication_is_atomic_and_restore_stops_at_checkpoint() {
        use std::os::windows::fs::OpenOptionsExt;
        let c = Case::new();
        let p = at(-11).bounds.min;
        let mut first = String::new();
        for i in 0..31 {
            let b = if i % 2 == 0 {
                "minecraft:stone"
            } else {
                "minecraft:glass"
            };
            let a = if i % 2 == 0 {
                "minecraft:glass"
            } else {
                "minecraft:stone"
            };
            let id = c.put(p, b, a);
            if i == 0 {
                first = id;
            }
        }
        assert_eq!(c.copies(), 1);
        c.open()
            .human(Change::Preview(
                at(-11).bounds,
                vec![Edit {
                    at: p,
                    before: "minecraft:glass".into(),
                    after: "minecraft:gold_block".into(),
                }],
            ))
            .unwrap();
        let pending = c.open();
        let commit = || pending.human(Change::Commit(pending.head.candidate_id.clone().unwrap()));
        let block = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(c.dir.join("state.json"))
            .unwrap();
        assert_eq!(commit().unwrap_err().code, "IO");
        assert_eq!(c.copies(), 1);
        assert_eq!(pending.head.record, c.open().head.record);
        drop(block);
        commit().unwrap();
        assert_eq!(c.copies(), 2);
        let checkpoint = c.open();
        let file = c.dir.join("batches").join(first);
        let bytes = std::fs::read(&file).unwrap();
        std::fs::write(&file, b"corrupted").unwrap();
        c.put(p, "minecraft:gold_block", "minecraft:glass");
        // 33 → 32 只需加载完整快照，但不能发布损坏的目标栈顶。
        let record = c.open().head.record;
        let events = c.dir.join("events");
        let top: Value =
            serde_json::from_slice(&std::fs::read(events.join(&record)).unwrap()).unwrap();
        let prev = events.join(top["undo"]["older"].as_str().unwrap());
        let clean = std::fs::read(&prev).unwrap();
        let mut changed: Value = serde_json::from_slice(&clean).unwrap();
        changed["undo"]["step"]["actor"] = json!("ai");
        std::fs::write(&prev, serde_json::to_vec(&changed).unwrap()).unwrap();
        assert_eq!(c.move_top(false).unwrap_err().code, "DAMAGED");
        assert_eq!(record, c.open().head.record);
        std::fs::write(&prev, clean).unwrap();
        c.move_top(false).unwrap();
        assert_eq!(checkpoint.head.snapshot, c.open().head.snapshot);
        assert_eq!(
            c.open().scene(None).unwrap().pair.at(p),
            Some("minecraft:gold_block")
        );
        let head = c.open().head.record;
        assert_eq!(c.move_top(false).unwrap_err().code, "DAMAGED");
        assert_eq!(c.open().head.record, head);
        std::fs::write(&file, bytes).unwrap();
        c.move_top(false).unwrap();
        assert_eq!(
            c.open().scene(None).unwrap().pair.at(p),
            Some("minecraft:glass")
        );
        c.move_top(true).unwrap();
        c.move_top(true).unwrap();
        assert_eq!(c.copies(), 2);
        assert_eq!(
            c.open().scene(None).unwrap().pair.at(p),
            Some("minecraft:glass")
        );
    }

    #[test]
    fn checkpoint_uses_uncompressed_bytes_and_rejects_swapped_pair() {
        let c = Case::new();
        let mut packed_bytes = 0;
        for part in 0..2 {
            let y = part * 8;
            let bounds = Bounds {
                min: [0, y, 0],
                max: [63, y + 7, 63],
            };
            let edits = (0..32768)
                .map(|i| Edit {
                    at: [i % 64, y + i / 4096, (i / 64) % 64],
                    before: AIR.into(),
                    after: "minecraft:stone".into(),
                })
                .collect();
            c.open().human(Change::Preview(bounds, edits)).unwrap();
            let id = c.open().head.candidate_id.unwrap();
            let b = std::fs::read(c.dir.join("batches").join(&id)).unwrap();
            assert!(b.starts_with(&[0x1f, 0x8b]));
            packed_bytes += b.len();
            c.open().human(Change::Commit(id)).unwrap();
            assert_eq!(c.copies(), 1 + part as usize);
        }
        assert!(packed_bytes < 4 << 20);
        let w = c.open();
        assert_eq!(w.scene(None).unwrap().pair.non_air, 65536 + 60);
        c.move_top(false).unwrap();
        assert_eq!(c.open().scene(None).unwrap().pair.non_air, 32768 + 60);
        c.move_top(true).unwrap();
        let dir = c.dir.join("revisions").join(&w.head.snapshot);
        // 用同一栋、同等方块数量、内部摘要仍正确的另一文件对替换，不能误当作原检查点。
        let other = c.dir.join("other");
        assert_eq!(w.export(&other).unwrap_err().code, "STALE");
        c.open().export(&other).unwrap();
        for file in ["building.schem", "building.regions.json"] {
            std::fs::copy(other.join(file), dir.join(file)).unwrap();
        }
        assert_eq!(c.ask(json!({"op":"read"}))["code"], "DAMAGED");
    }
    #[test]
    fn base_pair_and_initial_binding_are_mandatory() {
        let a = Case::new();
        let b = Case::new();
        let p = a.dir.join("revisions/base");
        for file in ["building.schem", "building.regions.json"] {
            std::fs::copy(b.dir.join("revisions/base").join(file), p.join(file)).unwrap();
        }
        assert_eq!(a.ask(json!({"op":"read"}))["code"], "DAMAGED");
        let state = a.dir.join("state.json");
        let mut json: Value = serde_json::from_slice(&std::fs::read(&state).unwrap()).unwrap();
        json.as_object_mut().unwrap().remove("base_sha256");
        std::fs::write(&state, serde_json::to_vec(&json).unwrap()).unwrap();
        assert_eq!(a.ask(json!({"op":"read"}))["code"], "DAMAGED");
    }

    #[test]
    fn workspace_format_is_exclusive_and_archive_is_bound_to_event() {
        let c = Case::new();
        let state = c.dir.join("state.json");
        let original = std::fs::read(&state).unwrap();
        let head: Value = serde_json::from_slice(&original).unwrap();
        assert_eq!(head["schema"], "svoxel.workspace.v4");
        assert!(head.get("record").is_none());
        assert_eq!(
            c.ask(json!({"op":"read"}))["workbench_version"],
            env!("CARGO_PKG_VERSION")
        );
        assert_eq!(head["workbench_version"], env!("CARGO_PKG_VERSION"));
        for action in 0..8 {
            let mut altered = head.clone();
            match action {
                0 => {
                    let map = altered.as_object_mut().unwrap();
                    map.remove("schema");
                    let id = map.remove("active_record").unwrap();
                    map.insert("record".to_string(), id);
                }
                6 => altered["schema"] = json!("svoxel.workspace.v2"),
                7 => altered["schema"] = json!("svoxel.workspace.v3"),
                1 => altered["schema"] = json!("svoxel.workspace.future"),
                2 => altered["workbench_version"] = json!("0.0.0"),
                3 => {
                    altered.as_object_mut().unwrap().remove("workbench_version");
                }
                4 => {
                    altered.as_object_mut().unwrap().remove("archive");
                }
                _ => altered["archive"]["waiting"] = json!(["not-a-real-event"]),
            }
            let input = serde_json::to_vec(&altered).unwrap();
            std::fs::write(&state, &input).unwrap();
            assert_eq!(
                c.ask(json!({"op":"read"}))["code"],
                if !(3..6).contains(&action) {
                    "UNSUPPORTED_WORKSPACE"
                } else {
                    "DAMAGED"
                }
            );
            assert_eq!(std::fs::read(&state).unwrap(), input);
        }
        std::fs::write(&state, &original).unwrap();
        assert_eq!(c.open().head.seq, 0);
    }

    #[test]
    fn query_many_boxes_shares_a_revision_and_obeys_one_total_limit() {
        let c = Case::new();
        let one = json!({"min":[-12,-8,18],"max":[-12,-8,18]});
        let other = json!({"min":[-11,-8,18],"max":[-11,-8,18]});
        let p = c.preview("first", -12);
        let q =
            c.ask(json!({"op":"read","candidate_id":p["candidate_id"],"boxes":[one,other,one]}));
        assert_eq!(q["results"][0]["states"][AIR], 1);
        assert_eq!(q["results"][1]["states"]["minecraft:stone"], 1);
        assert_eq!(q["results"][0], q["results"][2]);
        assert_eq!(q["rev"], 0);
        let big = json!({"min":[0,0,0],"max":[255,0,255]});
        for (boxes, code) in [
            (vec![big, one.clone()], "LIMIT"),
            (vec![], "INVALID"),
            (vec![one.clone(); 129], "INVALID"),
        ] {
            assert_eq!(c.ask(json!({"op":"read","boxes":boxes}))["code"], code);
        }
        assert_eq!(
            c.ask(json!({"op":"measure","box":one,"boxes":[other]}))["code"],
            "INVALID"
        );
        let a = json!({"start":[-12,-6,17],"areas":[{"min":[-12,-6,17],"max":[-10,-6,21]}],"goals":[[-11,-6,17],[-11,-6,17],[-12,-6,17]],"goals_only":true});
        let fast = c.ask(json!({"op":"measure","walk":a}));
        assert_eq!(fast["walk"]["steps"], json!([1, 1, 0]));
        assert_eq!(fast["walk"]["visited"], 2);
        let mut all = a;
        all["goals_only"] = json!(false);
        let full = c.ask(json!({"op":"measure","walk":all}));
        assert_eq!(full["walk"]["steps"], fast["walk"]["steps"]);
        assert_eq!(full["walk"]["visited"], 15);
    }

    #[test]
    fn candidate_crops_like_delivery_and_restores_old_coordinates() {
        let c = Case::new();
        let at = [-20, -6, 17];
        c.put(at, AIR, "minecraft:glass");
        let q=c.ask(json!({"op":"preview","request_id":"del","box":{"min":at,"max":at},"edits":[{"at":at,"before":"minecraft:glass","after":AIR}]}));
        let id = q["candidate_id"].as_str().unwrap();
        let r = c.ask(json!({"op":"read","candidate_id":id}));
        assert_eq!(r["size"], json!([3, 4, 5]));
        assert_eq!(r["offset"], json!([-12, -9, 17]));
        c.open().human(Change::Commit(id.into())).unwrap();
        let v = c.ask(json!({"op":"read"}));
        assert_eq!(v["size"], r["size"]);
        assert_eq!(v["offset"], r["offset"]);
        c.move_top(false).unwrap();
        assert_eq!(
            c.open().scene(None).unwrap().pair.at(at),
            Some("minecraft:glass")
        );
    }

    #[test]
    fn staging_sweep_does_not_touch_unknown_files_or_active_writers() {
        let c = Case::new();
        let batches = c.dir.join("batches");
        let foreign = batches.join(".someone.staging");
        std::fs::write(&foreign, b"legacy").unwrap();
        let live_path = batches.join(".1-2-3.staging");
        std::fs::write(&live_path, b"pending").unwrap();
        let lease = c.dir.join(".svx-batches-1-2-3.lease");
        std::fs::write(&lease, b"1-2-3").unwrap();
        let live = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&lease)
            .unwrap();
        live.lock().unwrap();
        c.open().reap_staging();
        assert!(live_path.is_file());
        drop(live);
        let orphan = batches.join(".a-b-c.staging");
        std::fs::write(&orphan, b"stopped").unwrap();
        std::fs::write(c.dir.join(".svx-batches-a-b-c.lease"), b"a-b-c").unwrap();
        c.open().reap_staging();
        assert!(!orphan.exists());
        assert!(foreign.is_file());
    }

    fn manual_preview() -> Change {
        let bounds = at(-11).bounds;
        Change::Preview(
            bounds,
            vec![Edit {
                at: bounds.min,
                before: "minecraft:stone".into(),
                after: "minecraft:glass".into(),
            }],
        )
    }

    #[test]
    fn restart_reclaims_only_unpublished_batch_and_event() {
        for visible in [false, true] {
            let c = Case::new();
            let other = c.dir.join("batches").join("foreign-file");
            std::fs::write(&other, b"unrelated").unwrap();
            let record = c.open().stop_publish_for_test(manual_preview(), visible);
            let state = c.open();
            assert_eq!(state.head.seq, u64::from(visible));
            assert_eq!(state.head.candidate_id.is_some(), visible);
            assert_eq!(c.dir.join("events").join(record).exists(), visible);
            assert_eq!(
                std::fs::read_dir(c.dir.join("batches")).unwrap().count(),
                1 + usize::from(visible)
            );
            assert_eq!(std::fs::read(&other).unwrap(), b"unrelated");
            assert!(!c.dir.join(".svx-publish.json").exists());
            assert_eq!(c.open().head.seq, state.head.seq);
        }
    }

    #[test]
    fn restart_reclaims_only_uncommitted_checkpoint() {
        let c = Case::new();
        let mut before = "minecraft:stone";
        let mut after = "minecraft:glass";
        for _ in 0..31 {
            c.put(at(-11).bounds.min, before, after);
            std::mem::swap(&mut before, &mut after);
        }
        let p = c.preview("checkpoint", -11);
        // 当前位置是玻璃，预期 stone 的请求必须被整笔拒绝。
        assert_eq!(p["code"], "CONFLICT");
        c.open()
            .human(Change::Preview(
                at(-11).bounds,
                vec![Edit {
                    at: at(-11).bounds.min,
                    before: before.into(),
                    after: after.into(),
                }],
            ))
            .unwrap();
        let w = c.open();
        let cmd = || Change::Commit(w.head.candidate_id.clone().unwrap());
        let record = w.stop_publish_for_test(cmd(), false);
        assert_eq!(c.copies(), 2);
        let reopen = c.open();
        assert_eq!(c.copies(), 1);
        assert_eq!(reopen.head.candidate_id, w.head.candidate_id);
        assert!(!c.dir.join("events").join(record).exists());
        reopen.human(cmd()).unwrap();
        assert_eq!(c.copies(), 2);
        assert_eq!(c.open().head.rev, 32);
    }

    fn discard_series(c: &Case, n: usize) -> Value {
        let mut first = Value::Null;
        for i in 0..n {
            let p = c.preview(&format!("try-{i}"), -11);
            if i == 0 {
                first = p.clone();
            }
            let reply = c.ask(json!({"op":"discard","request_id":format!("drop-{i}"),"candidate_id":p["candidate_id"]}));
            assert_eq!(reply["ok"], true, "{reply}");
        }
        first
    }

    #[test]
    fn cold_index_uses_only_the_committed_chain_and_rejects_a_missing_link() {
        let c = Case::new();
        let first = discard_series(&c, 2 * workspace::archive::GROUP + 1);
        let receipts = c.dir.join("receipts");
        let packs: Vec<_> = std::fs::read_dir(&receipts)
            .unwrap()
            .map(|f| f.unwrap().path())
            .filter(|p| p.extension().is_some_and(|s| s == "zip"))
            .collect();
        assert_eq!(packs.len(), 2);
        // 冷启动枚举到的无关归档不可拖垮有效链，也不能顶替链内缺失的 ZIP。
        for i in 0..8 {
            std::fs::write(receipts.join(format!("discarded-{i:064x}.zip")), b"orphan").unwrap();
        }
        let cold = || std::thread::scope(|s| s.spawn(|| c.preview("try-0", -11)).join().unwrap());
        assert_eq!(cold(), first);
        let head = std::fs::read_to_string(c.dir.join("state.json")).unwrap();
        let state: Value = serde_json::from_str(&head).unwrap();
        let last = receipts.join(format!(
            "discarded-{}.zip",
            state["archive"]["last"].as_str().unwrap()
        ));
        let prior = packs.iter().find(|p| **p != last).unwrap();
        let backup = std::fs::read(prior).unwrap();
        // 已预热的同线程索引也必须检查前序归档。截短、同长损坏及删除都不能写入。
        assert_eq!(c.preview("try-0", -11), first);
        let mut damaged = backup.clone();
        damaged[0] ^= 1;
        for bad in [&backup[..backup.len() - 1], &damaged[..]] {
            std::fs::write(prior, bad).unwrap();
            assert_eq!(c.preview("new-after-corruption", -11)["code"], "DAMAGED");
            assert_eq!(cold()["code"], "DAMAGED");
            std::fs::write(prior, &backup).unwrap();
            assert_eq!(c.preview("try-0", -11), first);
        }
        std::fs::remove_file(prior).unwrap();
        assert_eq!(c.preview("new-after-unlink", -11)["code"], "DAMAGED");
        assert_eq!(cold()["code"], "DAMAGED");
        std::fs::write(prior, backup).unwrap();
        assert_eq!(cold(), first);
        assert_eq!(
            std::fs::read_to_string(c.dir.join("state.json")).unwrap(),
            head
        );
    }

    #[test]
    fn archive_groups_share_one_byte_budget() {
        let c = Case::new();
        let first = discard_series(&c, workspace::archive::GROUP);
        // 合法 JSON 空白使全组超限，单个工作线程负责的文件仍低于上限。
        for entry in std::fs::read_dir(c.dir.join("events")).unwrap() {
            let path = entry.unwrap().path();
            let mut raw = std::fs::read(&path).unwrap();
            raw.resize(132 * 1024, b' ');
            std::fs::write(path, raw).unwrap();
        }
        assert_eq!(c.preview("after-limit", -11)["ok"], true);
        assert_eq!(c.preview("try-0", -11), first);
        assert_eq!(
            std::fs::read_dir(c.dir.join("batches")).unwrap().count(),
            workspace::archive::GROUP + 1
        );
    }

    #[test]
    fn archive_recovery_keeps_a_changed_original_and_retries_after_restore() {
        let c = Case::new();
        let first = discard_series(&c, workspace::archive::GROUP);
        let file = c
            .dir
            .join("batches")
            .join(first["candidate_id"].as_str().unwrap());
        c.open().stop_publish_for_test(manual_preview(), true);
        let bytes = std::fs::read(&file).unwrap();
        let mut changed = bytes.clone();
        changed[0] ^= 1;
        std::fs::write(&file, &changed).unwrap();
        assert!(matches!(Workspace::open(&c.dir),Err(e) if e.code=="DAMAGED"));
        assert_eq!(std::fs::read(&file).unwrap(), changed);
        std::fs::write(&file, bytes).unwrap();
        assert!(c.open().head.candidate_id.is_some());
        assert!(!file.exists());
        assert_eq!(c.preview("try-0", -11), first);
    }

    #[test]
    fn archive_rolls_back_before_publication_and_resumes_after_publication() {
        let c = Case::new();
        let first = discard_series(&c, workspace::archive::GROUP);
        for visible in [false, true] {
            c.open().stop_publish_for_test(manual_preview(), visible);
            let w = c.open();
            assert_eq!(w.head.candidate_id.is_some(), visible);
            assert_eq!(c.preview("try-0", -11), first);
            assert_eq!(c.open().head.seq, w.head.seq);
            assert_eq!(
                std::fs::read_dir(c.dir.join("receipts"))
                    .unwrap()
                    .flatten()
                    .filter(|e| e.path().extension().is_some_and(|s| s == "zip"))
                    .count(),
                usize::from(visible)
            );
            assert_eq!(
                std::fs::read_dir(c.dir.join("batches")).unwrap().count(),
                if visible {
                    1
                } else {
                    workspace::archive::GROUP
                }
            );
        }
    }

    #[test]
    fn malformed_transaction_does_not_delete_real_history() {
        let c = Case::new();
        let p = c.preview("a", -11);
        let batch = c
            .dir
            .join("batches")
            .join(p["candidate_id"].as_str().unwrap());
        let old = std::fs::read(&batch).unwrap();
        let mark = c.dir.join(".svx-publish.json");
        std::fs::write(&mark, b"{}").unwrap();
        assert_eq!(c.ask(json!({"op":"read"}))["code"], "DAMAGED");
        assert_eq!(std::fs::read(batch).unwrap(), old);
        assert!(mark.exists());
    }
}
