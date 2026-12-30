//! Sponge v3, https://github.com/SpongePowered/Schematic-Specification/blob/master/versions/schematic-3.md
use crate::{Model, Result, DATA_VERSION};
use flate2::{write::GzEncoder, Compression};
use std::{collections::BTreeMap, io::Write};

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
    pub(crate) fn schematic(&self) -> Result<Vec<u8>> {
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
        // The frame roles determine colours. Palette indices fit one VarInt byte.
        let mut palette = BTreeMap::from([("minecraft:air", 0u8)]);
        for &role in self.blocks.values() {
            let next = palette.len() as u8;
            palette.entry(role.0).or_insert(next);
        }
        for (&name, &index) in &palette {
            int(&mut nbt, name, index.into());
        }
        nbt.push(0);
        let [width, height, length] = self.size;
        let volume = width * height * length;
        tag(&mut nbt, 7, "Data");
        nbt.extend((volume as i32).to_be_bytes());
        let base = nbt.len();
        nbt.resize(base + volume, 0);
        for (cell, &role) in &self.blocks {
            let [x, y, z]: [usize; 3] = std::array::from_fn(|i| (cell[i] - self.min[i]) as usize);
            nbt[base + x + width * (z + length * y)] = palette[role.0];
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
