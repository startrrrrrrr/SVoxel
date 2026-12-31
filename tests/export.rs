//! Read back the bytes rather than assuming the audit mirrors the file.
mod common;
use common::Job;
use flate2::read::GzDecoder;
use std::collections::BTreeMap;
use std::io::Read;
use svoxel::{build, parse, Cell, Model};

fn read<const N: usize>(s: &mut &[u8]) -> [u8; N] {
    let mut data = [0; N];
    s.read_exact(&mut data).unwrap();
    data
}
fn int(s: &mut &[u8]) -> i32 {
    i32::from_be_bytes(read(s))
}
fn name<'a>(s: &mut &'a [u8]) -> &'a str {
    let len = u16::from_be_bytes(read(s)) as usize;
    let (v, tail) = s.split_at(len);
    *s = tail;
    std::str::from_utf8(v).unwrap()
}
fn tag(s: &mut &[u8], kind: u8, key: &str) {
    assert_eq!(read::<1>(s), [kind]);
    assert_eq!(name(s), key);
}

fn verify(m: &Model, input: &str) {
    let j = Job::new();
    j.start();
    j.preview(input);
    assert!(j.submit());
    let bytes = std::fs::read(j.0.join("output/SVoxel_frame.schem")).unwrap();
    let seen = read_blocks(bytes, m.size, m.min);
    let mut expected = BTreeMap::new();
    for edge in &m.edges {
        for &cell in &edge.cells {
            expected.entry(cell).or_insert_with(|| edge.block.clone());
        }
    }
    assert_eq!(seen.len(), m.block_count);
    assert_eq!(seen, expected);
}

#[test]
fn roundtrip_every_sample_including_negative_coordinates() {
    for input in [
        include_str!("../examples/house.json"),
        include_str!("../examples/curves.json"),
        include_str!("../examples/profiles.json"),
        include_str!("../examples/eave_17.json"),
    ] {
        let m = build(&parse(input).unwrap()).unwrap();
        verify(&m, input);
    }
}

#[test]
fn different_materials_cannot_overwrite_the_first_shared_joint() {
    let input = r#"{
      "schema":"svoxel.frame.v1",
      "points":{"A":[0,0,0],"B":[0,5,0],"C":[4,5,0]},
      "curves":[{"type":"line","points":["A","B"]},{"type":"line","points":["B","C"]}],
      "paths":[{"id":"post","role":"column","edges":["e1"]},
               {"id":"tie","role":"beam","edges":["e2"]}]
    }"#;
    let spec = parse(input).unwrap();
    let m = build(&spec).unwrap();
    assert_eq!(m.mixed_material_visits, 1);
    assert!(serde_json::to_value(&m).unwrap().get("warnings").is_none());
    verify(&m, input);
}

#[test]
fn profile_junctions_keep_sharp_and_tangent_cases_distinct() {
    let mut s = parse(include_str!("../examples/profiles.json")).unwrap();
    let m = build(&s).unwrap();
    assert_eq!(m.paths.len(), 10);
    assert_eq!(m.min, [-36, 0, -19]);
    assert_eq!(m.block_count, 274);
    assert_eq!(m.paths[2].closed, Some(true));
    assert_eq!(m.paths[2].smooth_at, ["A15", "B15"]);
    s.paths[3].smooth_at.push("J16".into());
    assert_eq!(build(&s).unwrap().paths[3].smooth_at.last().unwrap(), "J16");
}

#[test]
fn mirrored_porch_uses_both_crest_neighbors_and_no_extra_voxels() {
    let input = r#"{
      "schema":"svoxel.frame.v1",
      "points":{"L":[-7,7,26],"T":[0,14,26],"R":[7,7,26]},
      "curves":[{"type":"line","points":["L","T"]},{"type":"line","points":["T","R"]}],
      "paths":[{"id":"porch","role":"roof","edges":["e1","e2"]}]
    }"#;
    let s = parse(input).unwrap();
    let m = build(&s).unwrap();
    assert_eq!(m.block_count, 29);
    assert!(m.edges[0].cells.contains(&[-1, 14, 26]));
    assert!(m.edges[1].cells.contains(&[1, 14, 26]));
    verify(&m, input);
}

#[test]
fn preview_is_a_valid_rgb_png() {
    let j = Job::new();
    j.start();
    j.preview(include_str!("../examples/eave_17.json"));
    let data = std::fs::read(j.0.join(".svoxel/SVoxel_flow.png")).unwrap();
    let decoder = png::Decoder::new(std::io::Cursor::new(data));
    let mut reader = decoder.read_info().unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let result = reader.next_frame(&mut pixels).unwrap();
    assert_eq!(result.color_type, png::ColorType::Rgb);
    let (pixels, tail) = pixels.as_chunks::<3>();
    assert!(tail.is_empty() && pixels.iter().any(|p| p != &pixels[0]));
}

fn read_blocks(bytes: Vec<u8>, size: [usize; 3], min: Cell) -> BTreeMap<Cell, String> {
    let mut raw = vec![];
    GzDecoder::new(bytes.as_slice())
        .read_to_end(&mut raw)
        .unwrap();
    let s = &mut raw.as_slice();
    tag(s, 10, "");
    tag(s, 10, "Schematic");
    tag(s, 3, "Version");
    assert_eq!(int(s), 3);
    tag(s, 3, "DataVersion");
    assert_eq!(int(s), 3955);
    let [w, h, l] = ["Width", "Height", "Length"].map(|id| {
        tag(s, 2, id);
        u16::from_be_bytes(read(s)) as usize
    });
    assert_eq!([w, h, l], size);
    tag(s, 11, "Offset");
    assert_eq!(int(s), 3);
    let offset = [int(s), int(s), int(s)];
    assert_eq!(offset, min);
    tag(s, 10, "Blocks");
    tag(s, 10, "Palette");
    let mut palette = BTreeMap::new();
    while read::<1>(s) == [3] {
        let material = name(s);
        assert!(palette.insert(int(s), material).is_none());
    }
    assert_eq!(palette[&0], "minecraft:air");
    tag(s, 7, "Data");
    let data_len = int(s) as usize;
    let start = s.len();
    let mut seen = BTreeMap::new();
    for y in 0..h {
        for z in 0..l {
            for x in 0..w {
                let mut id = 0i32;
                for shift in [0, 7, 14, 21, 28] {
                    let byte = read::<1>(s)[0];
                    id |= i32::from(byte & 127) << shift;
                    if byte < 128 {
                        break;
                    }
                }
                if id != 0 {
                    let world: Cell = [
                        offset[0] + x as i32,
                        offset[1] + y as i32,
                        offset[2] + z as i32,
                    ];
                    seen.insert(world, palette[&id].to_owned());
                }
            }
        }
    }
    assert_eq!(start - s.len(), data_len);
    tag(s, 9, "BlockEntities");
    assert_eq!(read::<1>(s), [10]);
    assert_eq!(int(s), 0);
    assert_eq!(*s, &[0, 0, 0]);
    seen
}

#[test]
fn faces_require_two_reviews_and_export_the_previously_reviewed_blocks() {
    use serde_json::{json, Value};
    for text in [
        include_str!("../examples/surfaces/01_planar.json"),
        include_str!("../examples/surfaces/02_ruled.json"),
        include_str!("../examples/surfaces/03_revolve.json"),
        include_str!("../examples/surfaces/04_coons.json"),
        include_str!("../examples/surfaces/05_shared_roof.json"),
    ] {
        let j = Job::new();
        let drawing_id = j.drawing();
        let mut d: Value = serde_json::from_str(text).unwrap();
        d["session"] = j.read(".svoxel/SVoxel_flow.json")["session"].clone();
        d["drawing_id"] = drawing_id;
        j.write("design.json", d);
        assert!(j.exec(&["--plan", "design.json"]));
        assert!(j.exec(&["--preview"]));
        let wire = j.read(".svoxel/SVoxel_flow.geometry.json");
        assert_eq!(wire["building"]["fills"], json!([]));
        assert!(!j.0.join(".svoxel/SVoxel_levels.svg").exists());
        let approve = |g: &Value| {
            j.write("review.json",json!({"decision":"approve","revision":g["revision"],"reason":"自动回归，核对两阶段输出"}))
        };
        approve(&wire);
        assert!(j.submit());
        assert!(!j.0.join("output").exists());
        assert_eq!(j.read(".svoxel/SVoxel_wire.geometry.json"), wire);
        assert!(!j.submit());
        let solid = j.read(".svoxel/SVoxel_flow.geometry.json");
        assert_ne!(solid["revision"], wire["revision"]);
        assert_eq!(solid["edges"], wire["edges"]);
        assert!(solid["building"]["faces"][0]["added"].as_u64().unwrap() > 0);
        approve(&solid);
        assert!(j.submit());
        assert!(j.exec(&["--verify"]));
        let audit = j.read("output/SVoxel_frame.audit.json");
        assert_eq!(solid["building"], audit["building"]);
        assert_eq!(audit["frame_review"]["revision"], wire["revision"]);
        let map = read_blocks(
            std::fs::read(j.0.join("output/SVoxel_frame.schem")).unwrap(),
            serde_json::from_value(audit["size"].clone()).unwrap(),
            serde_json::from_value(audit["min"].clone()).unwrap(),
        );
        let mut expected = BTreeMap::new();
        for item in audit["edges"]
            .as_array()
            .unwrap()
            .iter()
            .chain(audit["building"]["fills"].as_array().unwrap())
        {
            for p in item["cells"].as_array().unwrap() {
                let coord: Cell = serde_json::from_value(p.clone()).unwrap();
                expected
                    .entry(coord)
                    .or_insert_with(|| item["block"].as_str().unwrap().to_owned());
            }
        }
        assert_eq!(map, expected);
        assert_eq!(map.len(), audit["block_count"].as_u64().unwrap() as usize);
    }
}

#[test]
fn edited_cells_roundtrip_without_rebuilding_the_design_or_moving_other_cells() {
    use serde_json::{json, Value};
    use std::fs;
    const FACTS: &str = ".svoxel/SVoxel_flow.geometry.json";
    let j = Job::new();
    let mut design: Value =
        serde_json::from_str(include_str!("../examples/surfaces/01_planar.json")).unwrap();
    design["drawing_id"] = j.drawing();
    design["session"] = j.read(".svoxel/SVoxel_flow.json")["session"].clone();
    j.write("design.json", design.clone());
    assert!(j.exec(&["--plan", "design.json"]) && j.exec(&["--preview"]));
    let approve = || {
        j.write("review.json", json!({"revision":j.read(FACTS)["revision"],"decision":"approve","reason":"已复核本稿"}));
        assert!(j.submit());
    };
    approve();
    let wire = j.read(".svoxel/SVoxel_wire.geometry.json");
    let before = j.read(FACTS);
    let mut expected = BTreeMap::<Cell, String>::new();
    for item in before["edges"]
        .as_array()
        .unwrap()
        .iter()
        .chain(before["building"]["fills"].as_array().unwrap())
    {
        for p in item["cells"].as_array().unwrap() {
            expected
                .entry(serde_json::from_value(p.clone()).unwrap())
                .or_insert_with(|| item["block"].as_str().unwrap().to_owned());
        }
    }
    // 减一格、补一格，总数相同，起点和尺寸都应按实际方块更新。
    let original = fs::read(j.0.join(".svoxel/SVoxel_flow.png")).unwrap();
    let revise = |edits: Value| {
        j.write(
            "review.json",
            json!({"revision":j.read(FACTS)["revision"],"decision":"revise",
            "reason":"核对外墙接缝和窗框方向","block_edits":edits}),
        );
        j.submit()
    };
    assert!(!revise(
        json!([{"at":[40000,1,0],"from":"minecraft:air","to":"minecraft:stone"}])
    ));
    assert_eq!(j.read(FACTS), before);
    assert!(revise(json!([
        {"at":[2,2,0],"from":"minecraft:light_blue_concrete","to":"minecraft:air"},
        {"at":[-1,0,0],"from":"minecraft:air","to":"minecraft:oak_log"},
        {"at":[5,4,0],"from":"minecraft:cyan_concrete","to":"minecraft:glass"}
    ])));
    assert!(!j.submit(), "a previous revision cannot be reused");
    let first = j.read(FACTS);
    assert_eq!(first["block_count"], before["block_count"]);
    assert_eq!(first["min"], json!([-1, 0, 0]));
    assert_eq!(first["size"], json!([18, 13, 1]));
    assert_eq!(first["block_revisions"][0]["revision"], before["revision"]);
    assert_eq!(
        first["block_revisions"][0]["block_edits"][1]["to"],
        "minecraft:oak_log[axis=y]"
    );
    assert_ne!(
        fs::read(j.0.join(".svoxel/SVoxel_flow.png")).unwrap(),
        original
    );
    assert!(revise(
        json!([{"at":[-1,0,0],"from":"minecraft:oak_log[axis=y]","to":"minecraft:oak_log[axis=x]"}])
    ));
    assert!(j.exec(&["--preview"]));
    assert!(!j.0.join("output").exists());
    assert_eq!(j.read(".svoxel/SVoxel_wire.geometry.json"), wire);
    assert_eq!(j.read("design.json"), design);
    let final_draft = j.read(FACTS);
    assert_eq!(final_draft["building"], before["building"]);
    assert_eq!(final_draft["edges"], before["edges"]);
    assert_eq!(
        final_draft["block_revisions"][1]["revision"],
        first["revision"]
    );
    approve();
    let audit = j.read("output/SVoxel_frame.audit.json");
    assert_eq!(audit["block_revisions"], final_draft["block_revisions"]);
    assert_eq!(audit["review"]["revision"], final_draft["revision"]);
    let got = read_blocks(
        fs::read(j.0.join("output/SVoxel_frame.schem")).unwrap(),
        [18, 13, 1],
        [-1, 0, 0],
    );
    assert!(expected.remove(&[2, 2, 0]).is_some());
    expected.insert([-1, 0, 0], "minecraft:oak_log[axis=x]".into());
    expected.insert([5, 4, 0], "minecraft:glass".into());
    assert_eq!(got, expected);
    fs::remove_file(j.0.join("design.json")).unwrap();
    fs::remove_file(j.0.join("review.json")).unwrap();
    assert!(j.exec(&["--verify"]));
}

#[test]
fn sponge_palette_indices_larger_than_one_byte_roundtrip() {
    use serde_json::{json, Value};
    let registry: Value = serde_json::from_str(include_str!("../data/blocks-1.21.1.json")).unwrap();
    let mut input = json!({"schema":"svoxel.frame.v1","points":{},"curves":[],"paths":[]});
    let names: Vec<_> = registry
        .as_object()
        .unwrap()
        .iter()
        .filter(|(id, v)| {
            v.as_object().unwrap().is_empty()
                && !id.contains("air")
                && !id.contains("void")
                && !id.ends_with(":light")
        })
        .take(150)
        .map(|(id, _)| id.clone())
        .collect();
    assert_eq!(names.len(), 150);
    for (i, name) in names.iter().enumerate() {
        let a = format!("a{i}");
        let b = format!("b{i}");
        let e = format!("e{i}");
        input["points"][&a] = json!([2 * i, 0, 0]);
        input["points"][&b] = json!([2 * i, 1, 0]);
        input["curves"]
            .as_array_mut()
            .unwrap()
            .push(json!({"type":"line","id":e,"points":[a,b]}));
        input["paths"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":e,"edges":[e],"block":name}));
    }
    let text = input.to_string();
    let model = build(&parse(&text).unwrap()).unwrap();
    verify(&model, &text);
}

#[test]
fn mod_jar_is_optional_and_mod_ids_reach_the_schematic() {
    use serde_json::{json, Value};
    use std::io::Write;
    use zip::write::SimpleFileOptions;
    let j = Job::new();
    let mods = j.0.join("mods");
    let tool = |args: &[&str]| {
        std::process::Command::new(j.0.join("SVoxel.exe"))
            .args(args)
            .output()
            .unwrap()
    };
    let list =
        || serde_json::from_slice::<Value>(&tool(&["--blocks", "testwood:"]).stdout).unwrap();
    assert_eq!(list()["matches"], 0);
    assert_eq!(list()["mod_namespaces"], json!({}));
    j.start();
    assert!(mods.is_dir());
    let file = mods.join("示例材质.jar");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&file).unwrap());
    let mut texture = vec![];
    {
        let mut png = png::Encoder::new(&mut texture, 1, 1);
        png.set_color(png::ColorType::Rgb);
        png.write_header()
            .unwrap()
            .write_image_data(&[32, 88, 120])
            .unwrap();
    }
    for (filename,bytes)in [
      ("assets/testwood/blockstates/beams/oak.json",br#"{"variants":{"axis=x":{"model":"testwood:block/beam"},"axis=z":[{"model":"testwood:block/beam"},{"model":"testwood:block/alternate"}]}}"#.as_slice()),
      ("assets/testwood/models/block/beam.json",br#"{"parent":"testwood:block/base","textures":{"wood":"testwood:block/plank"}}"#),
      ("assets/testwood/models/block/base.json",br##"{"textures":{"all":"#wood"}}"##),
      ("assets/testwood/textures/block/plank.png",texture.as_slice()),
      ("assets/testwood/blockstates/fence.json",br#"{"multipart":[{"when":{"OR":[{"north":"true"},{"north":"false"}]},"apply":{"model":"testwood:block/beam"}}]}"#),
      ("assets/testwood/blockstates/broken.json",b"not json"),
      ("assets/testwood/blockstates/empty.json",br#"{"variants":{"":[]}}"#),
      ("assets/testwood/blockstates/blank.json",br#"{"variants":{"":{"model":" "}}}"#),
      ("assets/testwood/blockstates/missing.json",br#"{"variants":{"":null}}"#),
      ("assets/testwood/blockstates/no_apply.json",br#"{"multipart":[{}]}"#),
      ("assets/testwood/blockstates/wrong_when.json",br#"{"multipart":[{"when":42,"apply":{"model":"a:block/b"}}]}"#),
      ("assets/testwood/blockstates/bad_choice.json",br#"{"variants":{"":[{"model":"testwood:block/beam"},null]}}"#),
      ("assets/minecraft/blockstates/oak_log.json",b"invalid overwrite"),
      ("assets/testwood/textures/block/not_a_block.png",b""),
      ("resourcepacks/opt/assets/testwood/blockstates/optional.json",b"{}"),
      ("assets/testwood/blockstates/../outside.json",b"{}"),
      ("example/Unused.class",b"never run") ] {
        zip.start_file(filename,SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated)).unwrap();
        zip.write_all(bytes).unwrap();
    }
    drop(zip.finish().unwrap());
    std::fs::write(mods.join("invalid.jar"), b"bad").unwrap();
    assert_eq!(list()["matches"], 2);
    assert!(list()["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|v| v.as_str().unwrap().contains("testwood:broken")));
    for filter in ["", "minecraft:", "unmatched"] {
        let index: Value = serde_json::from_slice(&tool(&["--blocks", filter]).stdout).unwrap();
        assert_eq!(index["mod_namespaces"], json!({"testwood":2}));
        assert_eq!(index["mod_candidates"], 2);
        assert!(index["ids"]
            .as_array()
            .unwrap()
            .iter()
            .all(|id| id.as_str().unwrap().starts_with("minecraft:")));
    }
    assert!(!list()["warnings"].as_array().unwrap().is_empty());
    let id = "testwood:beams/oak[axis=z]";
    let info: Value = serde_json::from_slice(&tool(&["--block", id]).stdout).unwrap();
    assert_eq!(info["preview_rgb"], json!([32, 88, 120]));
    assert!(info["defaults"].is_null());
    assert!(tool(&["--block", "testwood:fence[north=false]"])
        .status
        .success());
    for bad in [
        "testwood:broken",
        "testwood:beams/oak[axis=y]",
        "testwood:beams/oak[unknown=true]",
    ] {
        assert!(!tool(&["--block", bad]).status.success())
    }
    assert!(tool(&["--block", "minecraft:oak_log"]).status.success());
    let d = json!({"schema":"svoxel.frame.v1","points":{"a":[0,0,0],"b":[0,0,3]},
       "curves":[{"id":"line","type":"line","points":["a","b"]}],"paths":[{"id":"p","edges":["line"],"block":id}]});
    j.preview(&d.to_string());
    let mut approval = j.read("review.json");
    j.write("review.json",json!({"decision":"revise","revision":approval["revision"],
        "reason":"仅旋转一段模组木梁","block_edits":[{"at":[0,0,1],"from":id,"to":"testwood:beams/oak[axis=x]"}]}));
    assert!(j.submit());
    approval["revision"] = j.read(".svoxel/SVoxel_flow.geometry.json")["revision"].clone();
    j.write("review.json", approval);
    assert!(j.submit());
    let map = read_blocks(
        std::fs::read(j.0.join("output/SVoxel_frame.schem")).unwrap(),
        [1, 1, 4],
        [0, 0, 0],
    );
    assert_eq!(map[&[0, 0, 2]], id);
    assert_eq!(map[&[0, 0, 1]], "testwood:beams/oak[axis=x]");
    let manifest = std::fs::read_dir(j.0.join("建筑库"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path()
        .join("manifest.json");
    let m: Value = serde_json::from_slice(&std::fs::read(manifest).unwrap()).unwrap();
    assert_eq!(m["required_mod_namespaces"], json!(["testwood"]));
    assert!(j.exec(&["--verify"]));
    let invalid = mods.join("invalid-resource.jar");
    let mut z = zip::ZipWriter::new(std::fs::File::create(&invalid).unwrap());
    z.start_file(
        "assets/testwood/blockstates/beams/oak.json",
        SimpleFileOptions::default(),
    )
    .unwrap();
    z.write_all(br#"{"variants":{"":[{"model":"ok:block/beam"},{"model":"not a valid resource location"}]}}"#).unwrap();
    drop(z.finish().unwrap());
    assert!(tool(&["--block", id]).status.success());
    std::fs::remove_file(invalid).unwrap();
    let dup = mods.join("dup.jar");
    std::fs::copy(&file, &dup).unwrap();
    assert!(!tool(&["--block", id]).status.success());
    std::fs::remove_file(dup).unwrap();
    std::fs::remove_file(file).unwrap();
    assert!(!tool(&["--block", id]).status.success());
    assert_eq!(list()["matches"], 0);
    let offline = tool(&["--verify"]);
    assert!(!offline.status.success());
    let notice = String::from_utf8_lossy(&offline.stderr);
    assert!(
        notice.contains("已有文件与批准清单一致")
            && notice.contains("本机无法重新生成")
            && notice.contains("testwood"),
        "{notice}"
    );
    std::fs::write(j.0.join("output/SVoxel_frame.schem"), b"damaged").unwrap();
    let broken = tool(&["--verify"]);
    assert!(!broken.status.success());
    assert!(String::from_utf8_lossy(&broken.stderr).contains("已有文件核对失败"));
}

#[test]
fn preview_counts_match_the_merged_schematic_including_axis_states() {
    use serde_json::{json, Value};
    let j = Job::new();
    let mut design: Value =
        serde_json::from_str(include_str!("../examples/materials/wood.json")).unwrap();
    design["drawing_id"] = j.drawing();
    design["session"] = j.read(".svoxel/SVoxel_flow.json")["session"].clone();
    j.write("design.json", design);
    assert!(j.exec(&["--plan", "design.json"]));
    let counts = |args: &[&str]| {
        let result = std::process::Command::new(j.0.join("SVoxel.exe"))
            .current_dir(&j.0)
            .args(args)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let text = String::from_utf8(result.stdout).unwrap();
        assert!(text.contains("用料") && text.contains("--review"));
        let raw = text
            .lines()
            .find_map(|line| line.strip_prefix("material_counts = "))
            .unwrap();
        let by_block: BTreeMap<String, usize> = serde_json::from_str(raw).unwrap();
        let g = j.read(".svoxel/SVoxel_flow.geometry.json");
        assert_eq!(
            by_block.values().sum::<usize>(),
            g["block_count"].as_u64().unwrap() as usize
        );
        j.write("review.json",json!({"decision":"approve","revision":g["revision"],"reason":"核对当前稿的梁柱轴向和实际格数"}));
        by_block
    };
    let frame = counts(&["--preview"]);
    for axis in ["x", "y", "z"] {
        assert!(frame[&format!("minecraft:oak_log[axis={axis}]")] > 0);
    }
    assert!(!frame.contains_key("minecraft:stone_bricks"));
    let solid = counts(&["--review", "review.json"]);
    assert!(solid["minecraft:stone_bricks"] > 0);
    assert!(solid["minecraft:dark_oak_planks"] > 0);
    assert!(!solid.contains_key("minecraft:red_concrete"));
    assert!(j.submit());
    assert!(j.exec(&["--verify"]));
    let audit = j.read("output/SVoxel_frame.audit.json");
    let map = read_blocks(
        std::fs::read(j.0.join("output/SVoxel_frame.schem")).unwrap(),
        serde_json::from_value(audit["size"].clone()).unwrap(),
        serde_json::from_value(audit["min"].clone()).unwrap(),
    );
    let mut exported = BTreeMap::new();
    for name in map.into_values() {
        *exported.entry(name).or_insert(0usize) += 1;
    }
    assert_eq!(solid, exported);
}
