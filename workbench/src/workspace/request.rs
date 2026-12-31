//! 机器入口永远是 AI 身份，不能在 JSON 中声明角色或授予自己权限。
use super::*;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    op: String,
    request_id: Option<String>,
    workspace_id: Option<String>,
    base_rev: Option<u64>,
    schematic: Option<PathBuf>,
    regions: Option<PathBuf>,
    candidate_id: Option<String>,
    r#box: Option<Bounds>,
    boxes: Option<Vec<Bounds>>,
    edits: Option<Vec<Edit>>,
    geometry: Option<Box<serde_json::value::RawValue>>,
    clear: Option<Vec<geometry::Clear>>,
    target_id: Option<String>,
    mode: Option<String>,
    parent: Option<PathBuf>,
    walk: Option<query::Walk>,
    include_cells: Option<bool>,
}
fn need<T>(x: Option<T>, name: &str) -> Result<T> {
    x.ok_or_else(|| err("INVALID", format!("缺少 {name}")))
}
fn id(r: &Request) -> Result<&str> {
    r.request_id
        .as_deref()
        .filter(|s| !s.trim().is_empty() && s.len() <= 128)
        .ok_or_else(|| err("INVALID", "请提供 1…128 字节的 request_id"))
}
// 按原始 JSON 做归一化，不能用补全缺省值的结构重新计算。
// 只对写请求做这一步。类型检查仍直接读原文，以拒绝重复字段。
fn fingerprint(raw: &[u8]) -> Result<String> {
    let v: Value = serde_json::from_slice(raw).map_err(|e| err("BAD_REQUEST", e.to_string()))?;
    Ok(hash(v.to_string().as_bytes()))
}

impl Request {
    // 类型校验无法发现“字段拼对了，用错了操作”。在创建候选或占用请求号前拒绝。
    fn check_fields(&self) -> Result<()> {
        let op = self.op.as_str();
        let opening = matches!(op, "open_pair" | "open_blank");
        let reading = matches!(op, "read" | "measure");
        let fields = [
            ("workspace_id", self.workspace_id.is_some(), !opening),
            ("base_rev", self.base_rev.is_some(), !opening),
            ("schematic", self.schematic.is_some(), op == "open_pair"),
            ("regions", self.regions.is_some(), op == "open_pair"),
            (
                "candidate_id",
                self.candidate_id.is_some(),
                reading || matches!(op, "read_geometry" | "commit" | "discard"),
            ),
            (
                "box",
                self.r#box.is_some(),
                reading || matches!(op, "preview" | "preview_geometry" | "lock"),
            ),
            ("boxes", self.boxes.is_some(), reading),
            ("edits", self.edits.is_some(), op == "preview"),
            (
                "geometry",
                self.geometry.is_some(),
                op == "preview_geometry",
            ),
            ("clear", self.clear.is_some(), op == "preview_geometry"),
            (
                "target_id",
                self.target_id.is_some(),
                matches!(op, "undo" | "redo" | "read_geometry"),
            ),
            ("mode", self.mode.is_some(), op == "lock"),
            ("parent", self.parent.is_some(), op == "export_pair"),
            ("walk", self.walk.is_some(), op == "measure"),
            ("include_cells", self.include_cells.is_some(), reading),
        ];
        if let Some((name, _, _)) = fields
            .iter()
            .find(|(_, present, allowed)| *present && !allowed)
        {
            return Err(err("BAD_REQUEST", format!("{op} 不接受字段 {name}")));
        }
        Ok(())
    }
}

fn execute(dir: &Path, r: Request, raw: &[u8]) -> Result<Value> {
    if matches!(r.op.as_str(), "open_pair" | "open_blank") {
        let request = id(&r)?;
        let fp = fingerprint(raw)?;
        if dir.join("state.json").exists() {
            let w = Workspace::open(dir)?;
            return w
                .receipt(request, &fp)?
                .ok_or_else(|| err("EXISTS", "指定目录已有工作区，请用 read 或另选新目录"));
        }
        if r.op == "open_blank" {
            return Workspace::create_blank(dir, Some((request, &fp)));
        }
        let a = bytes(need(r.schematic.as_deref(), "schematic")?, 96 << 20)?;
        let b = bytes(need(r.regions.as_deref(), "regions")?, 128 << 20)?;
        let pair = pair::open(&a, &b)?;
        return Ok(Workspace::create(dir, &pair, vec![], Some((&a, &b)), Some((request, &fp)))?.1);
    }
    let w = Workspace::open(dir)?;
    if r.workspace_id
        .as_ref()
        .is_some_and(|s| s != &w.head.workspace_id)
    {
        return Err(err("WORKSPACE", "目标工作区不同"));
    }
    if matches!(r.op.as_str(), "read" | "measure" | "read_geometry")
        && r.base_rev.is_some_and(|n| n != w.head.rev)
    {
        return Err(err("STALE", "读取目标已变化，请省略 base_rev 读取当前稿"));
    }
    if r.op == "read_geometry" {
        let mut result = w.read_geometry(r.candidate_id.as_deref(), r.target_id.as_deref())?;
        if let Some(id) = r.request_id {
            result["request_id"] = json!(id)
        }
        return Ok(result);
    }
    if r.op == "read" || r.op == "measure" {
        let _active = presence::busy(dir, &r.op);
        let mut val = query::run(
            &w,
            r.r#box,
            r.boxes.as_deref(),
            r.candidate_id.as_deref(),
            r.walk,
            r.include_cells
                .unwrap_or(r.op == "read" && (r.r#box.is_some() || r.boxes.is_some())),
        )?;
        if let Some(id) = r.request_id {
            val["request_id"] = json!(id)
        }
        return Ok(val);
    }
    let request = id(&r)?.to_owned();
    let fp = fingerprint(raw)?;
    if let Some(reply) = w.receipt(&request, &fp)? {
        return Ok(reply);
    }
    match write(&w, r, &request, &fp) {
        Err(f)
            if matches!(
                f.code,
                "INVALID"
                    | "NO_CHANGE"
                    | "OUTSIDE"
                    | "LIMIT"
                    | "UNKNOWN_OP"
                    | "CONFLICT"
                    | "CANDIDATE"
                    | "STALE"
                    | "PENDING"
                    | "FORBIDDEN"
                    | "HISTORY"
            ) =>
        {
            // 仅在通过工作区检查和请求号验证之后记录拒绝。读请求绝不占用写请求号。
            let _guard = Workspace::guard(dir)?;
            let live = Workspace::read_current(dir)?;
            if live.head.workspace_id != w.head.workspace_id {
                return Err(err("WORKSPACE", "目标工作区已更换"));
            }
            if let Some(reply) = live.locked_receipt(&request, &fp)? {
                return Ok(reply);
            }
            let result = failure(live.info(), Some(&request), f);
            live.store_aux(Receipt {
                id: request,
                fingerprint: fp,
                reply: result.clone(),
            })?;
            Ok(result)
        }
        result => result,
    }
}

fn write(w: &Workspace, r: Request, request: &str, fp: &str) -> Result<Value> {
    let dir = &w.dir;
    if need(r.base_rev, "base_rev")? != w.head.rev {
        return Err(err("STALE", "过期的 base_rev，请重读后用新请求号操作"));
    }
    let change = match r.op.as_str() {
        "preview_geometry" => Change::Geometry(
            need(r.r#box, "box")?,
            geometry::Source {
                geometry: need(r.geometry, "geometry")?,
                clear: r.clear.unwrap_or_default(),
            },
        ),
        "preview" => Change::Preview(need(r.r#box, "box")?, need(r.edits, "edits")?),
        "commit" => Change::Commit(need(r.candidate_id, "candidate_id")?),
        "discard" => Change::Discard(need(r.candidate_id, "candidate_id")?),
        "undo" | "redo" => Change::History(r.op == "redo", need(r.target_id, "target_id")?),
        "lock" => Change::Protect(
            Area::from_box(need(r.r#box, "box")?)?,
            match r.mode.as_deref() {
                Some("protect") | None => false,
                Some("only") => true,
                _ => return Err(err("INVALID", "无效的 mode")),
            },
        ),
        "unlock" | "grant" | "confirm" => return Err(err("FORBIDDEN", "此操作仅在人工窗口提供")),
        "export_pair" => {
            let parent = need(r.parent, "parent")?.canonicalize()?;
            if parent.starts_with(w.dir.canonicalize()?) {
                return Err(err("INVALID", "请在工作区之外另存"));
            }
            // 请求号只在各自工作区内唯一，同一父目录可以装多栋同版本的建筑。
            let name = hash(
                &serde_json::to_vec(&(&w.head.workspace_id, request)).map_err(|e| e.to_string())?,
            );
            let dest = parent.join(format!("SVoxel-r{}-{}", w.head.rev, &name[..24]));
            let copy = w.pair()?.prepare_copy(&dest)?;
            let _lock = Workspace::guard(dir)?;
            let live = Workspace::read_current(dir)?;
            if let Some(reply) = live.locked_receipt(request, fp)? {
                return Ok(reply);
            }
            w.check_head(&live.head)?;
            let mut reply = w.info();
            reply["request_id"] = json!(request);
            reply["destination"] = json!(dest);
            reply["exported_pair_id"] = json!(copy.pair_id);
            reply["exported_sha256"] = json!(copy.digests);
            let intent = Workspace::export_intent(dir, request);
            let receipt = Receipt {
                id: request.into(),
                fingerprint: fp.into(),
                reply: reply.clone(),
            };
            transaction::store_locked(dir, &intent, &receipt)?;
            if let Err(message) = copy.publish() {
                let _ = fs::remove_file(&intent);
                return Err(err("IO", message));
            }
            // 导出不产生编辑事件。先登记到与拒绝回执共用的分页表，再结束导出事务。
            // 目录已经发布，补记失败仍保留原凭据，重试时据两份文件摘要恢复。
            if live.store_aux(receipt).is_ok() {
                let _ = fs::rename(&intent, Workspace::receipt_path(dir, request));
            }
            return Ok(reply);
        }
        _ => return Err(err("UNKNOWN_OP", "不支持该请求")),
    };
    w.mutate(change, Some((request, fp)))
}
fn failure(mut v: Value, request: Option<&str>, f: Fault) -> Value {
    if let Some(id) = request {
        v["request_id"] = json!(id);
    }
    v["ok"] = json!(false);
    v["code"] = json!(f.code);
    v["error"] = json!(f.message);
    if let Some(fields) = f.details.as_object() {
        v.as_object_mut().unwrap().extend(fields.clone())
    }
    v
}

pub fn run(dir: &Path, path: &Path) -> Value {
    dispatch(dir, bytes(path, 16 << 20), None)
}

// 长连接继续走原有解析、权限、前值、锁区、版本和回执校验。
pub(super) fn dispatch(
    dir: &Path,
    input: Result<Vec<u8>>,
    bound: Option<(&str, &mut crate::mods::Watch)>,
) -> Value {
    let mut request = None;
    let result = input.and_then(|input| {
        let raw = input.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&input);
        let mut r: Request = serde_json::from_slice(raw).map_err(|e| {
            if let Ok(v) = serde_json::from_slice::<Value>(raw) {
                request = v["request_id"]
                    .as_str()
                    .filter(|s| s.len() <= 128)
                    .map(str::to_owned);
            }
            err("BAD_REQUEST", e.to_string())
        })?;
        request = id(&r).ok().map(str::to_owned);
        r.check_fields()?;
        if let Some((expected, watch)) = bound {
            if matches!(r.op.as_str(), "open_pair" | "open_blank")
                || r.workspace_id.as_deref().is_some_and(|v| v != expected)
            {
                return Err(err("WORKSPACE", "持续会话只操作接入时的工作区"));
            }
            r.workspace_id = Some(expected.into());
            // 读取或测量人工候选时也要按本机资源重建预览。心跳和简单状态查询不扫描目录。
            let candidate_query =
                r.candidate_id.is_some() && matches!(r.op.as_str(), "read" | "measure");
            if candidate_query
                || matches!(
                    r.op.as_str(),
                    "preview" | "preview_geometry" | "commit" | "undo" | "redo"
                )
            {
                let generation = bytes(&dir.join(MOD_REFRESH), 128).unwrap_or_default();
                let notified = watch.changed();
                // 刷新失败时内核冻结旧索引，只拒绝依赖不可用模组的新状态。
                // 不阻断原版、历史和幂等回执，下次业务操作重试。
                let refreshed = if generation != watch.generation {
                    svoxel::blocks::refresh_mods(true)
                } else {
                    svoxel::blocks::sync_mods(notified)
                };
                if refreshed.is_ok() {
                    watch.generation = generation;
                }
            }
        }
        let op = r.op.clone();
        let reply = execute(dir, r, raw)?;
        if reply["ok"] == true {
            if let Some(id) = reply["workspace_id"].as_str() {
                // 只读目录、临时文件被占用等情况不影响原始 M3 结果和幂等回执。
                let _ = presence::accessed(dir, id, &op);
            }
        }
        Ok(reply)
    });
    result.unwrap_or_else(|f| {
        let info = Workspace::open(dir).map_or_else(|_| json!({}), |w| w.info());
        failure(info, request.as_deref(), f)
    })
}
