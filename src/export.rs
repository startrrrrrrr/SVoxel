//! Sponge v3, https://github.com/SpongePowered/Schematic-Specification/blob/master/versions/schematic-3.md
use crate::{Model, Result, DATA_VERSION};
use flate2::{write::GzEncoder, Compression};
use std::io::Write;

// Keep the palette small, explicit and free of version-dependent block states.
// The very same material IDs colour the preview and the exported blocks.
pub(crate) const MATERIALS: &[(&str, [u8; 3])] = &[
    ("minecraft:air", [0, 0, 0]),
    ("minecraft:white_concrete", [223, 229, 230]),
    ("minecraft:light_gray_concrete", [167, 172, 175]),
    ("minecraft:gray_concrete", [82, 88, 93]),
    ("minecraft:black_concrete", [42, 45, 53]),
    ("minecraft:brown_concrete", [135, 89, 60]),
    ("minecraft:red_concrete", [196, 65, 52]),
    ("minecraft:orange_concrete", [227, 116, 41]),
    ("minecraft:yellow_concrete", [249, 199, 51]),
    ("minecraft:lime_concrete", [117, 183, 42]),
    ("minecraft:green_concrete", [82, 128, 54]),
    ("minecraft:cyan_concrete", [17, 149, 154]),
    ("minecraft:light_blue_concrete", [68, 175, 227]),
    ("minecraft:blue_concrete", [62, 80, 172]),
    ("minecraft:purple_concrete", [135, 76, 181]),
    ("minecraft:magenta_concrete", [188, 76, 180]),
    ("minecraft:pink_concrete", [234, 141, 172]),
    ("minecraft:stone", [147, 150, 152]),
    ("minecraft:quartz_block", [243, 240, 232]),
    ("minecraft:stone_bricks", [137, 139, 137]),
    ("minecraft:oak_planks", [181, 144, 91]),
];
pub fn material(id: &str) -> Option<usize> {
    MATERIALS.iter().position(|v| v.0 == id).filter(|i| *i != 0)
}
fn tag(v: &mut Vec<u8>, kind: u8, name: &str) {
    v.push(kind);
    v.extend((name.len() as u16).to_be_bytes());
    v.extend(name.as_bytes());
}
fn int(v: &mut Vec<u8>, name: &str, n: i32) {
    tag(v, 3, name);
    v.extend(n.to_be_bytes());
}
impl Model {
    pub fn schematic(&self) -> Result<Vec<u8>> {
        let mut nbt = vec![];
        tag(&mut nbt, 10, "");
        tag(&mut nbt, 10, "Schematic");
        int(&mut nbt, "Version", 3);
        int(&mut nbt, "DataVersion", DATA_VERSION);
        for (name, n) in ["Width", "Height", "Length"].into_iter().zip(self.size) {
            tag(&mut nbt, 2, name);
            nbt.extend((n as i16).to_be_bytes());
        }
        tag(&mut nbt, 11, "Offset");
        nbt.extend(3i32.to_be_bytes());
        for x in self.min {
            nbt.extend(x.to_be_bytes())
        }
        tag(&mut nbt, 10, "Blocks");
        tag(&mut nbt, 10, "Palette");
        let mut used = [false; MATERIALS.len()];
        used[0] = true;
        for &i in self.blocks.values() {
            used[i] = true
        }
        let mut indices = [0u8; MATERIALS.len()];
        let mut next = 0;
        for (id, (name, _)) in MATERIALS.iter().enumerate() {
            if used[id] {
                indices[id] = next;
                int(&mut nbt, name, next.into());
                next += 1;
            }
        }
        nbt.push(0);
        // v3 uses VarInts. With fewer than 128 materials each index is one byte.
        const { assert!(MATERIALS.len() <= 128) };
        let [width, height, length] = self.size;
        let volume = width * height * length;
        tag(&mut nbt, 7, "Data");
        nbt.extend((volume as i32).to_be_bytes());
        let base = nbt.len();
        nbt.resize(base + volume, 0);
        for (cell, &material) in &self.blocks {
            let [x, y, z]: [usize; 3] = std::array::from_fn(|i| (cell[i] - self.min[i]) as usize);
            nbt[base + x + width * (z + length * y)] = indices[material];
        }
        tag(&mut nbt, 9, "BlockEntities");
        nbt.push(10);
        nbt.extend(0i32.to_be_bytes());
        nbt.extend([0, 0, 0]); // Blocks, Schematic, unnamed root
        let mut gz = GzEncoder::new(Vec::new(), Compression::default());
        gz.write_all(&nbt).map_err(|e| e.to_string())?;
        gz.finish().map_err(|e| e.to_string())
    }
}
