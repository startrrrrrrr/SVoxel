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
        self.schematic_with_binding(None)
    }

    // 只给归档中的交换副本追加 Metadata，保留原投影的 NBT 顺序和压缩结果。
    pub(crate) fn schematic_with_binding(&self, binding: Option<(&str, &str)>) -> Result<Vec<u8>> {
        // 空气为 0，按格点遍历顺序分配索引，保留既有小调色板的字节顺序。
        let mut palette = BTreeMap::from([("minecraft:air", 0u32)]);
        for (block, _) in self.blocks.values() {
            let next = palette.len() as u32;
            palette.entry(block.as_ref()).or_insert(next);
        }
        let [w, h, d] = self.size;
        let mut indices = vec![0u32; w * h * d];
        for (cell, (block, _)) in &self.blocks {
            let [x, y, z]: [usize; 3] = std::array::from_fn(|i| (cell[i] - self.min[i]) as usize);
            indices[x + w * (z + d * y)] = palette[block.as_ref()];
        }
        encode_grid(self.size, self.min, &palette, indices, binding)
    }
}

// 两个入口使用同一份 NBT、VarInt 和 gzip 编码。生产端保持原调色板顺序。
pub(crate) fn encode_grid(
    size: [usize; 3],
    min: crate::Cell,
    palette: &BTreeMap<&str, u32>,
    indices: impl IntoIterator<Item = u32>,
    binding: Option<(&str, &str)>,
) -> Result<Vec<u8>> {
    let [w, h, d] = size;
    let mut nbt = vec![];
    tag(&mut nbt, 10, "");
    tag(&mut nbt, 10, "Schematic");
    int(&mut nbt, "Version", crate::SCHEMATIC_VERSION);
    int(&mut nbt, "DataVersion", DATA_VERSION);
    for (name, n) in ["Width", "Height", "Length"].into_iter().zip(size) {
        tag(&mut nbt, 2, name);
        nbt.extend((n as i16).to_be_bytes());
    }
    tag(&mut nbt, 11, "Offset");
    nbt.extend(3i32.to_be_bytes());
    for x in min {
        nbt.extend(x.to_be_bytes())
    }
    tag(&mut nbt, 10, "Blocks");
    tag(&mut nbt, 10, "Palette");
    for (&name, &idx) in palette {
        int(&mut nbt, name, idx as i32);
    }
    nbt.push(0);
    tag(&mut nbt, 7, "Data");
    let len_at = nbt.len();
    nbt.extend([0; 4]);
    nbt.reserve(w * h * d);
    for mut index in indices {
        while index >= 128 {
            nbt.push((index as u8 & 127) | 128);
            index >>= 7;
        }
        nbt.push(index as u8);
    }
    let len = (nbt.len() - len_at - 4) as i32;
    nbt[len_at..len_at + 4].copy_from_slice(&len.to_be_bytes());
    tag(&mut nbt, 9, "BlockEntities");
    nbt.push(10);
    nbt.extend(0i32.to_be_bytes());
    nbt.push(0); // Blocks
    if let Some((pair, digest)) = binding {
        tag(&mut nbt, 10, "Metadata");
        for (key, value) in [("svoxel:pair_id", pair), ("svoxel:regions_sha256", digest)] {
            tag(&mut nbt, 8, key);
            let n = u16::try_from(value.len()).map_err(|_| "工作台绑定标识过长")?;
            nbt.extend(n.to_be_bytes());
            nbt.extend(value.as_bytes());
        }
        nbt.push(0);
    }
    nbt.extend([0, 0]); // Schematic, unnamed root
    let mut gz = GzEncoder::new(Vec::new(), Compression::default());
    gz.write_all(&nbt).map_err(|e| e.to_string())?;
    gz.finish().map_err(|e| e.to_string())
}
