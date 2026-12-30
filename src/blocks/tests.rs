use super::*;
use serde_json::json;

#[test]
fn minecraft_1211_registry_roundtrips_all_defaults() {
    let mut total = 0;
    assert_eq!(vanilla().len(), 1060);
    for (id, properties) in vanilla() {
        total += properties.values().map(Vec::len).product::<usize>();
        let state = inspect(id).unwrap();
        assert_eq!(inspect(&state.state).unwrap().state, state.state);
    }
    assert_eq!(total, 26684);
    assert_eq!(
        inspect("minecraft:oak_log").unwrap().state,
        "minecraft:oak_log[axis=y]"
    );
    assert_eq!(
        inspect("minecraft:spruce_stairs[half=top,facing=west]")
            .unwrap()
            .state,
        "minecraft:spruce_stairs[facing=west,half=top,shape=straight,waterlogged=false]"
    );
}

#[test]
fn invalid_or_unplaceable_blocks_do_not_become_concrete() {
    for name in [
        "minecraft:air",
        "minecraft:oak_log[axis=m]",
        "minecraft:oak_log[axis=x,axis=y]",
        "minecraft:oak_planks[axis=y]",
        "minecraft:iron_chain[axis=y]",
        "minecraft:does_not_exist",
        "minecraft:../stone",
        "oak_log",
        "minecraft:water",
    ] {
        assert!(Block::try_from(name.to_string()).is_err(), "{name}");
    }
    assert!(Block::try_from("minecraft:chain[axis=y]".to_string()).is_ok());
}

#[test]
fn explicit_blocks_survive_instances_and_solid_generation() {
    let mut design: Value = serde_json::from_str(include_str!(
        "../../examples/surfaces/06_parametric_eave.json"
    ))
    .unwrap();
    design["paths"][0]["block"] = json!("minecraft:oak_log[axis=x]");
    design["faces"][0]["block"] = json!("minecraft:bricks");
    let model = crate::building::render(
        &design.to_string(),
        crate::building::Target::Structure,
        true,
    )
    .unwrap()
    .0;
    assert!(model
        .edges
        .iter()
        .any(|e| e.id.starts_with("row.1.") && e.block == "minecraft:oak_log[axis=x]"));
    assert!(model
        .blocks
        .values()
        .any(|c| c.0.as_ref() == "minecraft:bricks"));
}

#[test]
fn slab_wall_and_posts_keep_occupancy_and_openings() {
    let mut d: Value =
        serde_json::from_str(include_str!("../../examples/space_house.json")).unwrap();
    let render = |v: &Value| {
        crate::building::render(&v.to_string(), crate::building::Target::Structure, true)
            .map(|o| o.0)
    };
    let old = render(&d).unwrap();
    d["paths"][0]["block"] = json!("minecraft:oak_log");
    d["floors"][0]["block"] = json!("minecraft:spruce_planks");
    d["floors"][0]["boundaries"][0]["block"] = json!("minecraft:stone_bricks");
    let m = render(&d).unwrap();
    assert!(old.blocks.keys().eq(m.blocks.keys()));
    assert_eq!(m.blocks[&[0, 1, 0]].0.as_ref(), "minecraft:oak_log[axis=y]");
    assert_eq!(m.blocks[&[1, 0, 1]].0.as_ref(), "minecraft:spruce_planks");
    assert_eq!(m.blocks[&[1, 1, 0]].0.as_ref(), "minecraft:stone_bricks");
    assert!(!m.blocks.contains_key(&[12, 1, 8]));
    let virtual_wall = d["floors"][1]["boundaries"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|b| b["construction"] == "virtual")
        .unwrap();
    virtual_wall["block"] = json!("minecraft:cobblestone");
    assert!(render(&d).is_err());
}

#[test]
fn role_defaults_still_use_all_legacy_concrete_colors() {
    for role in [
        "foundation",
        "floor",
        "column",
        "beam",
        "brace",
        "roof",
        "opening",
        "stair",
        "partition",
    ] {
        let (id, color) = crate::frame::default_color(role);
        assert_eq!(inspect(id).unwrap().preview_rgb, color)
    }
}
