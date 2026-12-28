//! Read back the bytes rather than assuming the audit mirrors the file.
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

fn verify(m: &Model) {
    let bytes = m.schematic().unwrap();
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
    assert_eq!([w, h, l], m.size);
    tag(s, 11, "Offset");
    assert_eq!(int(s), 3);
    let offset = [int(s), int(s), int(s)];
    assert_eq!(offset, m.min);
    tag(s, 10, "Blocks");
    tag(s, 10, "Palette");
    let mut palette = BTreeMap::new();
    while read::<1>(s) == [3] {
        let material = name(s);
        assert!(palette.insert(int(s), material).is_none());
    }
    assert_eq!(palette[&0], "minecraft:air");
    tag(s, 7, "Data");
    assert_eq!(int(s) as usize, w * h * l);
    let mut seen = BTreeMap::new();
    for y in 0..h {
        for z in 0..l {
            for x in 0..w {
                let id = read::<1>(s)[0] as i32;
                if id != 0 {
                    let world: Cell = [
                        offset[0] + x as i32,
                        offset[1] + y as i32,
                        offset[2] + z as i32,
                    ];
                    seen.insert(world, palette[&id]);
                }
            }
        }
    }
    tag(s, 9, "BlockEntities");
    assert_eq!(read::<1>(s), [10]);
    assert_eq!(int(s), 0);
    assert_eq!(*s, &[0, 0, 0]);
    let mut expected = BTreeMap::new();
    for edge in &m.edges {
        for &cell in &edge.cells {
            expected.entry(cell).or_insert(edge.block.as_str());
        }
    }
    assert_eq!(seen.len(), m.block_count);
    assert_eq!(seen, expected);
}

#[test]
fn roundtrip_every_sample_including_negative_coordinates() {
    for input in [
        include_str!("../examples/curves.json"),
        include_str!("../examples/profiles.json"),
        include_str!("../examples/eave_17.json"),
    ] {
        let m = build(&parse(input).unwrap()).unwrap();
        verify(&m);
    }
}

#[test]
fn different_materials_cannot_overwrite_the_first_shared_joint() {
    let mut spec = parse(include_str!("../examples/eave_17.json")).unwrap();
    spec.curves[1].block = "minecraft:orange_concrete".into();
    let m = build(&spec).unwrap();
    assert_eq!(m.mixed_material_visits, 1);
    assert_eq!(m.warnings.len(), 1);
    verify(&m);
}

#[test]
fn profile_junctions_keep_sharp_and_tangent_cases_distinct() {
    let mut s = parse(include_str!("../examples/profiles.json")).unwrap();
    let m = build(&s).unwrap();
    assert_eq!(m.paths.len(), 6);
    assert_eq!(m.min, [-36, 0, -19]);
    assert_eq!(m.block_count, 189);
    assert!(m.paths[2].closed);
    assert_eq!(m.paths[2].smooth_at, ["A15", "B15"]);
    s.paths[3].smooth_at.push("J16".into());
    assert!(build(&s).unwrap_err().contains("J16"));
}

#[test]
fn preview_is_a_valid_rgb_png() {
    let m = build(&parse(include_str!("../examples/eave_17.json")).unwrap()).unwrap();
    let data = m.preview().unwrap();
    let decoder = png::Decoder::new(std::io::Cursor::new(data));
    let mut reader = decoder.read_info().unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let result = reader.next_frame(&mut pixels).unwrap();
    assert_eq!(result.color_type, png::ColorType::Rgb);
    let (pixels, tail) = pixels.as_chunks::<3>();
    assert!(tail.is_empty() && pixels.iter().any(|p| p != &pixels[0]));
}
