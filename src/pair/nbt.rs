//! 只接受 SVoxel 交换副本使用的 Sponge v3 子集。逐层限长，拒绝未知结构和截断。
use super::{Material, Result, MAX_SCHEM};
use crate::{blocks, Cell, DATA_VERSION, MAX_VOLUME, SCHEMATIC_VERSION};
use flate2::bufread::GzDecoder;
use std::{collections::HashSet, io::Read};

pub(super) struct Schematic {
    pub size: [usize; 3],
    pub offset: Cell,
    pub id: String,
    pub binding: Option<String>,
    pub palette: Vec<Material>,
    pub data: Vec<u32>,
    pub non_air: usize,
}

struct Cursor<'a>(&'a [u8]);
impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n).ok_or("投影 NBT 截断")?;
        self.0 = b;
        Ok(a)
    }
    fn byte(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn short(&mut self) -> Result<usize> {
        Ok(u16::from_be_bytes(self.take(2)?.try_into().unwrap()) as usize)
    }
    fn int(&mut self) -> Result<i32> {
        Ok(i32::from_be_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn text(&mut self) -> Result<&'a str> {
        let n = self.short()?;
        std::str::from_utf8(self.take(n)?).map_err(|_| "NBT 字符串不是 UTF-8".into())
    }
    fn fields(
        &mut self,
        limit: usize,
        mut visit: impl FnMut(&mut Self, u8, &str) -> Result<()>,
    ) -> Result<()> {
        let mut seen = HashSet::new();
        loop {
            let kind = self.byte()?;
            if kind == 0 {
                return Ok(());
            }
            let name = self.text()?;
            if seen.len() >= limit || !seen.insert(name) {
                return Err("NBT 字段重复或数量超限".into());
            }
            visit(self, kind, name)?;
        }
    }
    fn palette(&mut self) -> Result<Vec<Material>> {
        let mut states = vec![];
        self.fields(65536, |c, kind, name| {
            if kind != 3 {
                return Err("调色板索引类型错误".into());
            }
            states.push((
                c.int()?,
                Material {
                    state: name.into(),
                    rgb: blocks::display_color(name)?,
                },
            ));
            Ok(())
        })?;
        states.sort_unstable_by_key(|p| p.0);
        if states.first().is_none_or(|p| p.1.state != "minecraft:air")
            || states.iter().enumerate().any(|(i, p)| p.0 != i as i32)
        {
            return Err("调色板不连续或 0 号不是空气".into());
        }
        Ok(states.into_iter().map(|p| p.1).collect())
    }
}

fn indices(bytes: &[u8], volume: usize, count: usize) -> Result<(Vec<u32>, usize)> {
    if bytes.len() < volume || bytes.len() > volume * 3 {
        return Err("方块数据长度与尺寸不符".into());
    }
    // 规范的单字节索引没有延续位。先跳过空气，避免给大面积空白逐格写零。
    let mut non_air = 0;
    if bytes.len() == volume {
        let mut data = vec![0u32; volume];
        for (i, &n) in bytes.iter().enumerate() {
            if n == 0 {
                continue;
            }
            if n >= 128 || n as usize >= count {
                return Err("单字节方块索引不合法".into());
            }
            data[i] = u32::from(n);
            non_air += 1;
        }
        return Ok((data, non_air));
    }
    let mut c = Cursor(bytes);
    let mut data = Vec::with_capacity(volume);
    for _ in 0..volume {
        let mut n = 0u32;
        for shift in [0, 7, 14] {
            let b = c.byte()?;
            n |= ((b & 127) as u32) << shift;
            if b < 128 {
                if shift > 0 && b == 0 {
                    return Err("方块索引非规范编码".into());
                }
                break;
            }
            if shift == 14 {
                return Err("方块索引过长".into());
            }
        }
        if n as usize >= count {
            return Err("方块索引超出调色板".into());
        }
        non_air += usize::from(n != 0);
        data.push(n);
    }
    if !c.0.is_empty() {
        return Err("方块数据有多余字节".into());
    }
    Ok((data, non_air))
}

pub(super) fn decode(raw: &[u8]) -> Result<Schematic> {
    let mut gz = GzDecoder::new(raw);
    // gzip 尾部的原长仅用于有限预分配，实际大小仍受解压上限和校验约束。
    let hint = raw
        .last_chunk::<4>()
        .map_or(0, |n| u32::from_le_bytes(*n) as usize);
    let mut buf = Vec::with_capacity(hint.min(MAX_VOLUME + 65536) + 1);
    gz.by_ref()
        .take(MAX_SCHEM as u64 + 1)
        .read_to_end(&mut buf)
        .map_err(|e| format!("投影 gzip 无效，{e}"))?;
    if buf.len() > MAX_SCHEM || !gz.into_inner().is_empty() {
        return Err("投影解压超限或有尾随内容".into());
    }
    let mut c = Cursor(&buf);
    if c.byte()? != 10 || !c.text()?.is_empty() || c.byte()? != 10 || c.text()? != "Schematic" {
        return Err("请选择 SVoxel 导出的 Sponge v3 投影".into());
    }
    let mut size = [0; 3];
    let (mut offset, mut id, mut binding, mut data) = (None, None, None, None);
    let (mut version, mut dv, mut palette) = (0, 0, vec![]);
    c.fields(9, |c, kind, name| {
        match (kind, name) {
            (3, "Version") => version = c.int()?,
            (3, "DataVersion") => dv = c.int()?,
            (2, "Width") => size[0] = c.short()?,
            (2, "Height") => size[1] = c.short()?,
            (2, "Length") => size[2] = c.short()?,
            (11, "Offset") if c.int()? == 3 => offset = Some([c.int()?, c.int()?, c.int()?]),
            (10, "Metadata") => c.fields(2, |c, t, k| {
                match (t, k) {
                    (8, "svoxel:pair_id") => id = Some(c.text()?.to_owned()),
                    (8, "svoxel:regions_sha256") => binding = Some(c.text()?.to_owned()),
                    _ => return Err("投影元数据格式不支持".into()),
                }
                Ok(())
            })?,
            (10, "Blocks") => c.fields(3, |c, t, k| {
                match (t, k) {
                    (10, "Palette") => palette = c.palette()?,
                    (7, "Data") => {
                        let n = c.int()? as usize;
                        data = Some(c.take(n)?);
                    }
                    (9, "BlockEntities") if c.byte()? == 10 && c.int()? == 0 => (),
                    _ => return Err("Blocks 内容不属于 SVoxel 交换格式".into()),
                }
                Ok(())
            })?,
            _ => return Err(format!("不支持的投影字段或类型 {name}")),
        }
        Ok(())
    })?;
    if c.0 != [0] || version != SCHEMATIC_VERSION || dv != DATA_VERSION {
        return Err("Schematic 结构、Version 或 DataVersion 不符".into());
    }
    let id = id.ok_or("缺少 pair_id，请改选归档 workbench 内的成对文件")?;
    let offset = offset.ok_or("缺少 Offset")?;
    if size.iter().any(|&n| !(1..=32767).contains(&n))
        || size.iter().map(|&n| n as u64).product::<u64>() > MAX_VOLUME as u64
        || offset.iter().any(|v| v.unsigned_abs() > 30_000_000)
    {
        return Err("投影尺寸或 Offset 越界".into());
    }
    let (data, non_air) = indices(
        data.ok_or("缺少 Blocks.Data")?,
        size.iter().product(),
        palette.len(),
    )?;
    Ok(Schematic {
        size,
        offset,
        id,
        binding,
        palette,
        data,
        non_air,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn varints_are_bounded_and_exact() {
        assert_eq!(
            indices(&[0, 127, 128, 1, 255, 255, 3], 4, 65536).unwrap(),
            (vec![0, 127, 128, 65535], 3)
        );
        assert_eq!(indices(&[0, 2, 0], 3, 3).unwrap(), (vec![0, 2, 0], 1));
        assert!(indices(&[128], 1, 256).is_err());
        for invalid in [&[128][..], &[128, 0], &[1, 0], &[128, 128, 128], &[3]] {
            assert!(indices(invalid, 1, 3).is_err());
        }
    }
}
