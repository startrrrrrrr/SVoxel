mod drawing;
mod handoff;
mod keywords;
use crate::building::{self, Target};
use drawing::Drawing;
// 任务目录保存设计快照和阶段意见。空间取舍由外部设计者复核。
use crate::{build, output, parse, Model, Result};
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

pub const GUIDE: &str = include_str!("../使用说明.md");
pub const MEASURE_GUIDE: &str = include_str!("../几何测量.md");
const STATE: &str = "SVoxel_flow.json";
const PREVIEW: &str = "SVoxel_flow.png";
const GEOMETRY: &str = "SVoxel_flow.geometry.json";
const DESIGN_NEXT: &str = "第 8 步，除用户明确要求白模外，先用 --blocks 查原版和 mod_namespaces 中的模组，用 --block 核对候选和最终状态。按风格自主选材，在 plan 中记录候选与取舍。第 9 步，按图转译，写明各构件 block、本次 session 和 drawing_id，再执行 --plan design.json。";
const REVIEW_NEXT: &str = "请对照规划图.svg、预览和实际格点核对空间、用料与方向，白模核对统一用料。在 reason 中写明本稿实测结果，再执行 --review。";

pub enum Action {
    Start,
    Drawing,
    DesignPreview,
    Verify,
    Plan(PathBuf),
    Preview(PathBuf),
    Review(PathBuf),
    Measure(PathBuf),
}

#[derive(PartialEq, Serialize, Deserialize)]
struct Plan {
    schema: String,
    drawing_id: String,
    session: String,
    request: String,
    concept: String,
    plan: String,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Decision {
    Approve,
    Revise,
}

#[derive(Serialize, Deserialize)]
struct Review {
    revision: String,
    decision: Decision,
    reason: String,
}

// 保存本次实际使用的内容。只比较副本、输入和预览是否一致，不给设计打分。
#[derive(PartialEq, Serialize, Deserialize)]
struct Source {
    path: PathBuf,
    text: String,
}

fn read(path: &Path, limit: u64) -> Result<String> {
    let info = fs::metadata(path).map_err(|e| format!("无法读取 {}，{e}", path.display()))?;
    if !info.is_file() || info.len() > limit {
        return Err(format!(
            "{} 需要是 {} KiB 以内的普通文件",
            path.display(),
            limit >> 10
        ));
    }
    fs::read_to_string(path).map_err(|e| format!("请使用 UTF-8 文件 {}，{e}", path.display()))
}

fn decode<T: serde::de::DeserializeOwned>(s: &str) -> Result<T> {
    serde_json::from_str(s.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("无法读取流程数据，{e}"))
}
fn encode<T: Serialize>(item: &T) -> Result<Vec<u8>> {
    serde_json::to_vec(item).map_err(|e| e.to_string())
}

impl Source {
    fn open(path: PathBuf) -> Result<Self> {
        let path = std::path::absolute(path).map_err(|e| e.to_string())?;
        Ok(Self {
            text: read(&path, 4 << 20)?,
            path,
        })
    }
    fn unchanged(&self, step: &str) -> Result<()> {
        if read(&self.path, 4 << 20)? != self.text {
            return Err(format!("{} 已变化，请重新执行 {step}", self.path.display()));
        }
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
struct Draft {
    revision: String,
    // 统一设计引用 Flow.plan，只有旧线框的几何输入才是另一份文件。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    frame: Option<Source>,
}

#[derive(Serialize, Deserialize)]
struct Flow {
    session: String,
    drawing: Option<Drawing>,
    plan: Option<Source>,
    draft: Option<Draft>,
    // 只保留上一份预览的输入，供按需比较。不能据它恢复或批准旧稿。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    previous: Option<crate::measure::Snapshot>,
    // 有批准意见即为终态，草稿快照仅供只读核对。
    approved: Option<Review>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    frame_review: Option<Review>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    wire_sha256: Option<String>,
}

// 空白和零宽格式字符都不能单独充当意见。内容是否合理留给设计者。
fn unfilled(text: &str) -> bool {
    text.chars().all(|c| {
        c.is_whitespace()
            || c.is_control()
            || matches!(c,
        '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' |
        '\u{2060}'..='\u{206f}' | '\u{feff}')
    })
}

impl Flow {
    fn load(path: &Path) -> Result<Self> {
        let mut state: Self = decode(&read(path, 64 << 20)?)?;
        // 兼容旧快照。只折叠路径和正文都相同的副本，核验时不回写磁盘。
        if let (Some(plan), Some(draft)) = (&state.plan, &mut state.draft) {
            if draft.frame.as_ref() == Some(plan) {
                draft.frame = None;
            }
        }
        Ok(state)
    }

    fn remember(&mut self) -> Result<()> {
        if self.draft.is_some() {
            let unified = self.plan(false)?.unified();
            let draft = self.draft.take().unwrap();
            // 退回或换稿后，比较仍须使用上次预览时的内容，不能重读已修改的文件。
            let text = match draft.frame {
                Some(frame) => frame.text,
                None => self.plan.as_ref().unwrap().text.clone(),
            };
            self.previous = Some(crate::measure::Snapshot {
                revision: draft.revision,
                text,
                unified,
                solid: self.frame_review.is_some(),
            });
        }
        Ok(())
    }

    fn drawing(&self) -> Result<&Drawing> {
        self.drawing
            .as_ref()
            .ok_or("请先完成并核对规划图.svg，执行 --drawing 领取 drawing_id，再提交设计。".into())
    }

    fn submit_drawing(&mut self, root: &Path, work: &Path) -> Result<()> {
        let drawing = Drawing::submit(root)?;
        if let Some(prev) = &self.drawing {
            if prev.text == drawing.text {
                println!("图纸内容未变，保留当前进度。\ndrawing_id = {}", prev.id);
                if self.plan.is_none() {
                    println!("{DESIGN_NEXT}");
                }
                return Ok(());
            }
        }
        // 换图必须重新转译。图号、阶段和旧复核资格在同一笔保存中切换。
        self.remember()?;
        self.drawing = Some(drawing);
        self.plan = None;
        self.frame_review = None;
        self.wire_sha256 = None;
        self.save(work)?;
        println!(
            "规划图已接收。{DESIGN_NEXT}\ndrawing_id = {}",
            self.drawing()?.id
        );
        Ok(())
    }

    fn save(&self, work: &Path) -> Result<()> {
        output::publish(work, [(work.join(STATE), encode(self)?)], |_| Ok(()))
    }

    // 交付前对照实际输入。终态只用批准时保存的内容，移走原始 JSON 仍可验收。
    fn plan(&self, live: bool) -> Result<Plan> {
        let source = self
            .plan
            .as_ref()
            .ok_or("请先使用当前 drawing_id 执行 --plan design.json")?;
        if live {
            source.unchanged("--plan")?;
        }
        let p: Plan = decode(&source.text)?;
        if p.drawing_id != self.drawing()?.id {
            return Err(
                "drawing_id 与当前图纸不符。请核对当前图稿并填写 --drawing 返回的图号。".into(),
            );
        }
        if !matches!(p.schema.as_str(), building::SCHEMA | keywords::LEGACY) {
            return Err("缺少或不支持的方案 schema，请明确指定协议。".into());
        }
        if p.session != self.session
            || [&p.request, &p.concept, &p.plan]
                .iter()
                .any(|s| unfilled(s))
        {
            return Err("请填写本次 --start 给出的 session、request、concept、plan".into());
        }
        if self
            .draft
            .as_ref()
            .is_some_and(|d| d.frame.is_none() != p.unified())
        {
            return Err("预览和设计版本不符，请重新提交方案".into());
        }
        Ok(p)
    }

    // 统一设计的源文件已由 plan(live) 核对。旧线框要单独核对几何文件。
    fn draft_text(&self) -> Result<&str> {
        let draft = self.draft.as_ref().ok_or("请先执行 --preview")?;
        if let Some(frame) = &draft.frame {
            if self.approved.is_none() {
                frame.unchanged("--preview")?;
            }
            Ok(&frame.text)
        } else {
            Ok(&self.plan.as_ref().ok_or("缺少统一设计")?.text)
        }
    }

    fn delivery(&self, model: &Model, plan: &Plan, png: Vec<u8>) -> Result<[Vec<u8>; 3]> {
        let r = self.approved.as_ref().ok_or("任务尚未批准")?;
        let draft = self.draft.as_ref().ok_or("缺少批准稿")?;
        if !matches!(r.decision, Decision::Approve)
            || r.revision != draft.revision
            || unfilled(&r.reason)
        {
            return Err("复核记录与批准稿不一致".into());
        }
        let audit = encode(&Record {
            geometry: model,
            design: plan,
            revision: &draft.revision,
            review: Some(r),
            frame_review: self.frame_review.as_ref(),
        })?;
        Ok([model.schematic()?, png, audit])
    }

    fn measure(&self, query: &str, unified: bool) -> Result<String> {
        let draft = self
            .draft
            .as_ref()
            .ok_or("请先执行 --preview，再查询当前稿")?;
        crate::measure::run(
            query,
            &draft.revision,
            self.draft_text()?,
            unified,
            self.frame_review.is_some(),
            self.previous.as_ref(),
        )
    }

    fn verify(&self, out: &Path) -> Result<()> {
        let review = self.approved.as_ref().ok_or("任务尚未批准，没有正式成果")?;
        output::check_dir(out, true).map_err(|e| e.to_string())?;
        let plan = self.plan(false)?;
        // 核验仍重建三份正式成果，不生成仅供待审预览的 SVG 和几何 JSON。
        let (model, _) = self.reconstruct(&plan, false)?;
        let expected = self.delivery(&model, &plan, model.preview()?)?;
        for (name, bytes) in output::NAMES.into_iter().zip(expected) {
            if !output::matches(&out.join(name), &bytes) {
                return Err(format!("{name} 与批准稿不一致。未改动任何成果。"));
            }
        }
        println!(
            "核对通过。规划图与三份正式成果均与批准稿 {} 一致。任务已结束。",
            review.revision
        );
        Ok(())
    }
}

#[derive(Serialize)]
struct Record<'a> {
    #[serde(flatten)]
    geometry: &'a Model,
    design: &'a Plan,
    revision: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    review: Option<&'a Review>,
    #[serde(skip_serializing_if = "Option::is_none")]
    frame_review: Option<&'a Review>,
}

impl Plan {
    fn unified(&self) -> bool {
        self.schema == building::SCHEMA
    }
}
struct Preview {
    model: Model,
    png: Vec<u8>,
    facts: Vec<u8>,
    levels: Option<Vec<u8>>,
}
const LEVELS: &str = "SVoxel_levels.svg";
impl Flow {
    fn reconstruct(&self, plan: &Plan, draw_sheet: bool) -> Result<(Model, String)> {
        let text = self.draft_text()?;
        if !plan.unified() {
            return Ok((build(&parse(text)?)?, String::new()));
        }
        let stage = if self.frame_review.is_some() {
            Target::Structure
        } else {
            Target::Frame
        };
        building::render(text, stage, draw_sheet)
    }

    fn render(&self, plan: &Plan) -> Result<Preview> {
        let (model, svg) = self.reconstruct(plan, true)?;
        let levels = (!svg.is_empty()).then(|| svg.into_bytes());
        let draft = self.draft.as_ref().ok_or("请先执行 --preview")?;
        let png = model.preview()?;
        let facts = encode(&Record {
            geometry: &model,
            design: plan,
            revision: &draft.revision,
            review: None,
            frame_review: self.frame_review.as_ref(),
        })?;
        Ok(Preview {
            model,
            png,
            facts,
            levels,
        })
    }

    fn show(&self, work: &Path, p: Preview, first: Option<Preview>) -> Result<()> {
        let state = (work.join(STATE), encode(self)?);
        let image = (work.join(PREVIEW), p.png);
        let geometry = (work.join(GEOMETRY), p.facts);
        let has_levels = p.levels.is_some();
        let stage = match (p.levels, first) {
            (Some(svg), Some(wire)) => {
                // 第一阶段的快照与第二阶段的预览一起提交，失败时原稿仍可重试。
                output::publish(
                    work,
                    [
                        state,
                        image,
                        geometry,
                        (work.join(LEVELS), svg),
                        (work.join("SVoxel_wire.png"), wire.png),
                        (work.join("SVoxel_wire.geometry.json"), wire.facts),
                    ],
                    |_| Ok(()),
                )?;
                "主体已批准，现为实体化预览。尚未交付。"
            }
            (Some(svg), None) => {
                output::publish(
                    work,
                    [state, image, geometry, (work.join(LEVELS), svg)],
                    |_| Ok(()),
                )?;
                if self.frame_review.is_some() {
                    "实体化预览"
                } else {
                    "主体线框预览"
                }
            }
            (None, Some(wire)) => {
                output::publish(
                    work,
                    [
                        state,
                        image,
                        geometry,
                        (work.join("SVoxel_wire.png"), wire.png),
                        (work.join("SVoxel_wire.geometry.json"), wire.facts),
                    ],
                    |_| Ok(()),
                )?;
                "主体已批准，现为曲面实体预览。尚未交付。"
            }
            (None, None) => {
                output::publish(work, [state, image, geometry], |_| Ok(()))?;
                match p.model.building.as_ref() {
                    Some(b) if b.stage == Target::Structure => "曲面实体预览",
                    Some(_) => "主体线框预览",
                    None => "主体线框预览。仅交付基本线框，不得另做额外版本。",
                }
            }
        };
        println!("{stage}\n预览 .svoxel/{PREVIEW}\n几何记录 .svoxel/{GEOMETRY}");
        if has_levels {
            println!("分区图 .svoxel/{LEVELS}");
        }
        // 只统计导出器将使用的最终占格，交叉边与被覆盖的面不能重复计数。
        let mut counts = std::collections::BTreeMap::<&str, usize>::new();
        for (block, _) in p.model.blocks.values() {
            *counts.entry(block).or_default() += 1;
        }
        println!("material_counts = {}", serde_json::json!(counts));
        println!(
            "revision = {}\n可用 --measure 查询当前稿的几何关系，格式见 --measure-help。\n{REVIEW_NEXT}",
            self.draft.as_ref().unwrap().revision
        );
        Ok(())
    }

    fn register(&mut self, file: PathBuf, work: &Path) -> Result<()> {
        let incoming = Source::open(file)?;
        keywords::check(&incoming.text, false)?;
        let p: Plan = decode(&incoming.text)?;
        if p.drawing_id != self.drawing()?.id {
            return Err("本次设计缺少有效 drawing_id，须填写当前 --drawing 返回的图号。".into());
        }
        if self.plan.is_some() && self.plan(false)?.schema != p.schema {
            return Err("同一图稿不能切换设计协议，请保留原 schema。".into());
        }
        let mut keep = false;
        if p.unified() {
            let new = building::resolve(&incoming.text)?;
            if let (Some(prev), Target::Structure) = (&self.plan, new.target) {
                let earlier = self.plan(false)?;
                let old = building::resolve(&prev.text)?;
                if old.target != Target::Structure {
                    return Err("线框任务不能追加实体化阶段".into());
                }
                // 只比较真正参与主体的控制点、曲线、角色和精度。分区修改不影响批准。
                keep = self.frame_review.is_some()
                    && earlier == p
                    && encode(&new.frame)? == encode(&old.frame)?;
            }
        }
        self.remember()?;
        self.plan = Some(incoming);
        self.plan(true)?;
        if !keep {
            self.frame_review = None;
            self.wire_sha256 = None;
        }
        self.save(work)?;
        if p.unified() {
            println!(
                "已记录统一设计，执行 --preview 查看{}。",
                if keep {
                    "实体化修订稿"
                } else {
                    "主体线框"
                }
            );
        } else {
            println!("已记录方案。请用 --preview 提交建筑基本线框。");
        }
        Ok(())
    }
}

fn new_id() -> Result<String> {
    // 每次重做预览都换稿号，旧意见不得自动套用到新稿。
    let ns = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_nanos();
    Ok(format!("{ns:x}-{:x}", std::process::id()))
}

// 不指定项目时保持原单任务入口。命名项目共享 EXE 和 mods，各用独立的任务锁。
pub fn run(action: Action) -> Result<()> {
    run_project(action, None)
}

pub fn run_project(mut action: Action, project: Option<&str>) -> Result<()> {
    let exe = std::env::current_exe()
        .and_then(fs::canonicalize)
        .map_err(|e| e.to_string())?;
    let app = exe.parent().ok_or("无法定位程序目录")?;
    let task = handoff::Task::open(app, project, &mut action)?;
    let root = task.root.as_path();
    let work = root.join(".svoxel");
    let out = root.join("output");
    let start = matches!(action, Action::Start);
    let missing = "请先执行 --start 获取说明和任务编号";
    if !output::plain_path(&work, true).map_err(|e| e.to_string())? {
        if !start {
            return Err(missing.into());
        }
        output::check_dir(&out, false).map_err(|e| e.to_string())?;
        let mods = app.join("mods");
        if !output::plain_path(&mods, true).map_err(|e| e.to_string())? {
            fs::create_dir(&mods).map_err(|e| format!("不能建立 mods 目录，{e}"))?;
        }
        fs::create_dir(&work).map_err(|e| format!("不能建立任务目录，{e}"))?;
    }
    let lock_path = work.join("lock");
    output::plain_path(&lock_path, false).map_err(|e| e.to_string())?;
    let lock = fs::File::options()
        .create(start)
        .truncate(false)
        .read(true)
        .write(true)
        .open(lock_path)
        .map_err(|e| format!("无法打开任务锁，{e}"))?;
    lock.try_lock()
        .map_err(|_| "此任务正在处理中，请稍后重试")?;
    let path = work.join(STATE);
    let mut state: Flow = if output::plain_path(&path, false).map_err(|e| e.to_string())? {
        Flow::load(&path)?
    } else {
        if !start {
            return Err(missing.into());
        }
        output::check_dir(&out, false).map_err(|e| e.to_string())?;
        let fresh = Flow {
            session: new_id()?,
            drawing: None,
            plan: None,
            draft: None,
            previous: None,
            approved: None,
            frame_review: None,
            wire_sha256: None,
        };
        fresh.save(&work)?;
        fresh
    };

    if matches!(action, Action::Verify) {
        if state.approved.is_some() {
            state.drawing()?.check(root)?;
        }
        return state.verify(&out);
    }
    if state.approved.is_some() {
        return Err("任务已批准并永久结束，仅可 --verify 核对。请直接交付原件并停止，不要另开任务、复制加工或生成补充文件。".into());
    }
    output::check_dir(&out, false).map_err(|e| e.to_string())?;
    // 重读说明不重开任务，尤其不能用 --start 抹去待审稿。
    if start {
        println!("{GUIDE}\nsession = {}", state.session);
        if let Some(name) = project {
            println!("本次任务目录为 {}。后续命令均使用 SVoxel.exe --project {name} 加动作，相对文件名从该任务目录读取。",root.display());
        }
        let Some(drawing) = &state.drawing else {
            println!("新任务请先比选方案并绘制规划图.svg。检查图纸后执行 --drawing，取得图号前不要编写几何数据。除用户明确要求白模外，交图后须主动查询原版与模组方块再选材。");
            return Ok(());
        };
        if drawing.check(root).is_err() {
            println!("当前图纸缺失或已改动，请恢复原图或执行 --drawing 提交新版。");
            return Ok(());
        }
        println!("drawing_id = {}", drawing.id);
        match (&state.plan, &state.draft) {
            (_, Some(d)) => println!("当前待复核稿 {}。{REVIEW_NEXT}", d.revision),
            (Some(_), None) => {
                println!("已提交方案。按说明执行 --preview。改图须重新 --drawing 和 --plan。")
            }
            _ => println!("{DESIGN_NEXT}"),
        }
        return Ok(());
    }
    if matches!(action, Action::Drawing) {
        return state.submit_drawing(root, &work);
    }
    state.drawing()?.check(root)?;
    if let Action::Plan(file) = action {
        return state.register(file, &work);
    }
    let plan = state.plan(true)?;
    if let Action::Measure(file) = action {
        // 查询继续只读，批准时仅为明确留在任务目录的 query.json 复算测量。
        println!(
            "{}",
            state.measure(&read(&file, 256 << 10)?, plan.unified())?
        );
        return Ok(());
    }
    let review = match action {
        Action::DesignPreview => {
            if !plan.unified() {
                return Err("原有线框流程请执行 --preview frame.json".into());
            }
            state.draft = Some(Draft {
                revision: new_id()?,
                frame: None,
            });
            None
        }
        Action::Preview(file) => {
            if plan.unified() {
                return Err(
                    "统一设计请执行不带文件参数的 --preview。设计数据改动后请重新 --plan。".into(),
                );
            }
            let frame = Source::open(file)?;
            keywords::check(&frame.text, true)?;
            if state
                .draft
                .as_ref()
                .and_then(|d| d.frame.as_ref())
                .is_some_and(|old| old.text != frame.text)
            {
                state.remember()?;
            }
            state.draft = Some(Draft {
                revision: new_id()?,
                frame: Some(frame),
            });
            None
        }
        Action::Review(file) => {
            let draft = state
                .draft
                .as_ref()
                .ok_or("请先执行 --preview 生成待复核稿")?;
            let r: Review = decode(&read(&file, 4 << 20)?)?;
            if r.revision != draft.revision {
                return Err("意见不属于当前预览稿，请重新查看预览和稿号".into());
            }
            if unfilled(&r.reason) {
                return Err("请提交本次复核说明 reason".into());
            }
            Some(r)
        }
        _ => unreachable!(),
    };
    let preview = state.render(&plan)?;
    let Some(review) = review else {
        return state.show(&work, preview, None);
    };
    if !output::matches(&work.join(PREVIEW), &preview.png)
        || !output::matches(&work.join(GEOMETRY), &preview.facts)
        || preview
            .levels
            .as_ref()
            .is_some_and(|svg| !output::matches(&work.join(LEVELS), svg))
    {
        return Err("预览图、分区图或几何记录缺失或已变化，请重新执行 --preview 和复核".into());
    }
    if matches!(review.decision, Decision::Revise) {
        state.remember()?;
        state.save(&work)?;
        if plan.unified() {
            println!("已退回本稿。修改同一份设计，换材时用 --block 复查新状态，再执行 --plan design.json 和 --preview。");
        } else {
            println!("已退回本稿。请修改线框并重新执行 --preview 和复核。");
        }
        return Ok(());
    }

    if plan.unified()
        && state.frame_review.is_none()
        && preview
            .model
            .building
            .as_ref()
            .is_some_and(|b| b.target == Target::Structure)
    {
        state.wire_sha256 = Some(handoff::sha256(&preview.png));
        state.frame_review = Some(review);
        state.draft.as_mut().unwrap().revision = new_id()?;
        let next = state.render(&plan)?;
        return state.show(&work, next, Some(preview));
    }
    let Preview {
        model, png, levels, ..
    } = preview;
    // 终态与三件成果一并提交。写入、回读或目录核对失败则保留待审稿。
    let archive = task.destination(&state.session)?;
    state.approved = Some(review);
    let [schem, image, audit] = state.delivery(&model, &plan, png)?;
    let [sch_name, img_name, log_name] = output::NAMES;
    if !output::plain_path(&out, true).map_err(|e| e.to_string())? {
        fs::create_dir(&out).map_err(|e| format!("无法创建 output，{e}"))?;
    }
    output::check_dir(&out, false).map_err(|e| e.to_string())?;
    output::publish(
        &work,
        [
            (out.join(sch_name), schem),
            (out.join(img_name), image),
            (out.join(log_name), audit),
            (work.join(STATE), encode(&state)?),
        ],
        |artifacts| {
            state
                .drawing()
                .and_then(|d| d.check(root))
                .map_err(io::Error::other)?;
            output::check_dir(&out, true)?;
            // 只将通过回读、与本次批准稿相同的字节交给 MAI。目录改名是最后一步。
            handoff::publish(
                &task,
                &archive,
                &state,
                &model,
                levels.as_deref(),
                artifacts,
            )
        },
    )?;
    println!("建筑归档  {}", archive.join("manifest.json").display());
    for name in output::NAMES {
        println!("已核对  output/{name}");
    }
    println!("任务已结束。请执行 --verify，向用户提供已有规划图.svg、上述原件及必要说明。不要补画、另存副本或自行开启新任务。");
    Ok(())
}
