//! 只在 JAR 里读取资源，永不解压到磁盘、加载类或执行模组。
use super::*;
use std::{
    fs::{self, File},
    io::{BufReader, Read},
    path::Path,
};
use zip::ZipArchive;
type Archive = ZipArchive<BufReader<File>>;
const JSON_LIMIT: u64 = 1024 * 1024;
const PNG_LIMIT: u64 = 4 * 1024 * 1024;

#[derive(Default)]
pub(super) struct Catalog {
    archives: Vec<(String, Archive)>,
    pub(super) ids: BTreeMap<String, Vec<usize>>,
    pub(super) warnings: Vec<String>,
    pub(super) sources: BTreeMap<String, usize>,
    colors: BTreeMap<String, [u8; 3]>,
    states: BTreeMap<String, Info>,
}

fn id_for_entry(entry: &str) -> Option<String> {
    let (ns, suffix) = entry.strip_prefix("assets/")?.split_once('/')?;
    if ns == "minecraft" {
        return None;
    }
    let name = suffix.strip_prefix("blockstates/")?.strip_suffix(".json")?;
    let id = format!("{ns}:{name}");
    valid_id(&id).then_some(id)
}
fn read_entry(z: &mut Archive, path: &str, limit: u64) -> Option<Vec<u8>> {
    let file = z.by_name(path).ok()?;
    if file.size() > limit || file.compressed_size() > limit * 2 || !file.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= limit).then_some(bytes)
}

impl Catalog {
    pub(super) fn read(root: &Path) -> Result<Self> {
        let mut data = Self::default();
        if !crate::output::plain_path(root, true).map_err(|e| e.to_string())? {
            return Ok(data);
        }
        let mut paths = Vec::new();
        for e in fs::read_dir(root).map_err(|e| e.to_string())? {
            let p = e.map_err(|e| e.to_string())?.path();
            if p.extension().is_some_and(|v| v.eq_ignore_ascii_case("jar")) {
                paths.push(p);
                if paths.len() > 1024 {
                    return Err("mods 中的 JAR 超过 1024 个".into());
                }
            }
        }
        paths.sort();
        for p in paths {
            let filename = p.file_name().unwrap().to_string_lossy().into_owned();
            if let Err(err) = data.index(&p, &filename) {
                data.warnings.push(format!("{filename} 已跳过，{err}"))
            }
        }
        for (id, owners) in &data.ids {
            if owners.len() > 1 && data.warnings.len() < 64 {
                data.warnings
                    .push(format!("{id} 有多个来源，须移除重复模组后再使用"))
            }
        }
        Ok(data)
    }
    fn index(&mut self, p: &Path, name: &str) -> Result<()> {
        if !crate::output::plain_path(p, false).map_err(|e| e.to_string())? {
            return Err("文件不可用".into());
        }
        let file = File::open(p).map_err(|e| e.to_string())?;
        if file.metadata().map_err(|e| e.to_string())?.len() > 1024 * 1024 * 1024 {
            return Err("单个文件超过 1 GiB".into());
        }
        let z = ZipArchive::new(BufReader::new(file)).map_err(|e| e.to_string())?;
        if z.len() > 250_000 {
            return Err("归档条目过多".into());
        }
        let index = self.archives.len();
        let ids: Vec<_> = z
            .file_names()
            .filter_map(|v| id_for_entry(&v.ok()?))
            .collect();
        if self.ids.len() + ids.len() > 100_000 {
            return Err("方块资源过多".into());
        }
        self.sources.insert(name.into(), ids.len());
        // 无方块定义的 JAR 不占用句柄，也不会仅凭物品贴图创建方块。
        if !ids.is_empty() {
            for id in ids {
                self.ids.entry(id).or_default().push(index);
            }
            self.archives.push((name.into(), z));
        }
        Ok(())
    }
    fn resource(&mut self, owner: usize, path: &str, limit: u64) -> Option<Vec<u8>> {
        let own = &mut self.archives[owner].1;
        if own.index_for_name(path).is_some() {
            return read_entry(own, path, limit);
        }
        let mut found = None;
        for (i, (_, z)) in self.archives.iter().enumerate() {
            if z.index_for_name(path).is_some() && found.replace(i).is_some() {
                return None;
            }
        }
        read_entry(&mut self.archives[found?].1, path, limit)
    }
    fn texture(&mut self, owner: usize, model: &str) -> Option<(String, [u8; 3])> {
        let mut model = model.to_owned();
        let mut variables = BTreeMap::new();
        let mut seen = BTreeSet::new();
        for _ in 0..12 {
            if !seen.insert(model.clone()) {
                break;
            }
            let Some(path) = asset(&model, "models", "json") else {
                break;
            };
            let Some(bytes) = self.resource(owner, &path, JSON_LIMIT) else {
                break;
            };
            let parsed: Value = serde_json::from_slice(&bytes).ok()?;
            if let Some(table) = parsed["textures"].as_object() {
                for (k, v) in table {
                    if let Some(v) = v.as_str() {
                        variables.entry(k.clone()).or_insert_with(|| v.to_owned());
                    }
                }
            }
            let Some(parent) = parsed["parent"].as_str() else {
                break;
            };
            model = parent.to_owned()
        }
        let primary = [
            "all", "side", "front", "texture", "wall", "top", "end", "particle",
        ];
        for k in primary
            .into_iter()
            .chain(variables.keys().map(String::as_str))
            .take(32)
        {
            let Some(mut v) = variables.get(k).map(String::as_str) else {
                continue;
            };
            for _ in 0..12 {
                let Some(key) = v.strip_prefix('#') else {
                    break;
                };
                let Some(other) = variables.get(key) else {
                    break;
                };
                v = other.as_str()
            }
            if let Some(t) = self.read_texture(owner, v) {
                return Some(t);
            }
        }
        None
    }

    fn read_texture(&mut self, owner: usize, texture: &str) -> Option<(String, [u8; 3])> {
        let path = asset(texture, "textures", "png")?;
        let key = format!("{owner}:{path}");
        if let Some(rgb) = self.colors.get(&key) {
            return Some((texture.into(), *rgb));
        }
        let rgb = preview::average(&self.resource(owner, &path, PNG_LIMIT)?)?;
        self.colors.insert(key, rgb);
        Some((texture.into(), rgb))
    }

    pub(super) fn inspect(&mut self, id: &str, p: &State) -> Result<Info> {
        let key = state_id(id, p);
        if let Some(info) = self.states.get(&key) {
            return Ok(info.clone());
        }
        let info = self.resolve(id, p)?;
        // 只缓存本次命令使用过的小定义。下一次启动会重新枚举 JAR。
        if self.states.len() < 2048 && info.properties.values().map(Vec::len).sum::<usize>() < 128 {
            self.states.insert(key, info.clone());
        }
        Ok(info)
    }

    fn resolve(&mut self, id: &str, p: &State) -> Result<Info> {
        let owners = self.ids.get(id).ok_or_else(|| {
            format!("未找到 {id} 的方块资源，请检查 EXE 同级 mods 目录和 --blocks 列表")
        })?;
        let &[owner] = owners.as_slice() else {
            let jars: Vec<_> = owners
                .iter()
                .map(|i| self.archives[*i].0.as_str())
                .collect();
            return Err(format!("{id} 来源冲突，涉及文件 {jars:?}"));
        };
        let (ns, name) = id.split_once(':').unwrap();
        let path = format!("assets/{ns}/blockstates/{name}.json");
        let bytes = read_entry(&mut self.archives[owner].1, &path, JSON_LIMIT)
            .ok_or_else(|| format!("{id} 方块状态资源不可读或超过大小限制"))?;
        let v: Value =
            serde_json::from_slice(&bytes).map_err(|e| format!("{id} 无法解析方块状态，{e}"))?;
        let (props, model) = select(id, &v, p)?;
        let sample = model
            .and_then(|m| self.texture(owner, m))
            .or_else(|| self.read_texture(owner, &format!("{ns}:block/{name}")));
        let (texture, preview_rgb, basis) = match sample {
            Some((path, rgb)) => (Some(path), rgb, "texture_average"),
            None => (None, [155, 155, 155], "fallback"),
        };
        Ok(Info{id:id.into(),state:state_id(id,p),source:self.archives[owner].0.clone(),
        properties:props,defaults:None,preview_rgb,texture,basis,usable:true,
        note:Some("JAR 为静态资源声明，无法确认运行时注册、完整属性、默认方向或方块实体数据。仅写入明确指定的状态，预览采用代表色。".into())})
    }
}

fn asset(id: &str, kind: &str, ext: &str) -> Option<String> {
    let (ns, path) = id.split_once(':').unwrap_or(("minecraft", id));
    if !valid_id(&format!("{ns}:{path}")) {
        return None;
    }
    Some(format!("assets/{ns}/{kind}/{path}.{ext}"))
}

fn model(v: &Value) -> Option<&str> {
    if let Some(a) = v.as_array() {
        a.iter().find_map(|x| x.get("model")?.as_str())
    } else {
        v.get("model")?.as_str()
    }
}

fn add_prop(props: &mut Props, k: &str, v: &str) {
    if !atom(k) {
        return;
    }
    let values = props.entry(k.into()).or_default();
    for s in v.trim_start_matches('!').split('|').filter(|x| atom(x)) {
        if !values.iter().any(|x| x == s) {
            values.push(s.into());
        }
    }
}

// multipart 条件仅描述渲染，不从属性名称推断默认值。遍历所有分支以收集可见值。
fn condition(node: &Value, p: &State, props: &mut Props) -> bool {
    let mut ok = true;
    if let Some(map) = node.as_object() {
        for (k, v) in map {
            if let Some(clauses) = v.as_array() {
                let mut matches = k != "OR";
                for expr in clauses {
                    let value = condition(expr, p, props);
                    if k == "OR" {
                        matches |= value
                    } else {
                        matches &= value
                    }
                }
                ok &= matches
            } else if let Some(s) = v.as_str() {
                add_prop(props, k, s);
                if let Some(want) = p.get(k) {
                    ok &= s.trim_start_matches('!').split('|').any(|x| x == want)
                        ^ s.starts_with('!');
                }
            }
        }
    }
    ok
}

fn select<'a>(id: &str, def: &'a Value, p: &State) -> Result<(Props, Option<&'a str>)> {
    let mut props = Props::new();
    let mut picked = None;
    if let Some(table) = def["variants"].as_object().filter(|x| !x.is_empty()) {
        let mut found = false;
        for (rule, v) in table {
            let mut ok = true;
            for part in rule.split(',').filter(|v| !v.is_empty()) {
                let (k, val) = part
                    .split_once('=')
                    .ok_or_else(|| format!("{id} 变体规则非法"))?;
                add_prop(&mut props, k, val);
                if let Some(want) = p.get(k) {
                    ok &= val.split('|').any(|s| want == s)
                }
            }
            if ok {
                found = true;
                picked = picked.or_else(|| model(v));
            }
        }
        validate(id, &props, p)?;
        if !found {
            return Err(format!("{id} 无匹配状态组合"));
        }
    } else if let Some(parts) = def["multipart"].as_array().filter(|x| !x.is_empty()) {
        for part in parts {
            if condition(&part["when"], p, &mut props) {
                picked = picked.or_else(|| model(&part["apply"]));
            }
        }
        validate(id, &props, p)?;
    } else {
        return Err(format!("{id} 没有可读取的 variants 或 multipart"));
    }
    Ok((props, picked))
}
