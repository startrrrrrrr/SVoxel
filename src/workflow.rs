mod drawing;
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
#[derive(Serialize, Deserialize)]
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
    frame: Source,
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
    fn remember(&mut self) -> Result<()> {
        if let Some(draft) = self.draft.take() {
            self.previous = Some(crate::measure::Snapshot {
                revision: draft.revision,
                text: draft.frame.text,
                unified: self.plan(false)?.unified(),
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
                return Ok(());
            }
        }
        // 换图必须重新转译。图号、阶段和旧复核资格在同一笔保存中切换。
        self.remember()?;
        self.drawing = Some(drawing);
        self.plan = None;
        self.frame_review = None;
        self.save(work)?;
        println!("规划图已接收。现在按图转译，写入本次 session 和 drawing_id，再执行 --plan design.json。\ndrawing_id = {}",self.drawing()?.id);
        Ok(())
    }

    fn save(&self, work: &Path) -> Result<()> {
        output::publish(work, [(work.join(STATE), encode(self)?)], || Ok(()))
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
        Ok(p)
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

    fn verify(&self, out: &Path) -> Result<()> {
        let review = self.approved.as_ref().ok_or("任务尚未批准，没有正式成果")?;
        output::check_dir(out, true).map_err(|e| e.to_string())?;
        let plan = self.plan(false)?;
        let p = self.render(&plan)?;
        let expected = self.delivery(&p.model, &plan, p.png)?;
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
    fn render(&self, plan: &Plan) -> Result<Preview> {
        let draft = self.draft.as_ref().ok_or("请先执行 --preview")?;
        let text = &draft.frame.text;
        let (model, levels) = if plan.unified() {
            if text != &self.plan.as_ref().unwrap().text {
                return Err("预览和统一设计版本不符".into());
            }
            let stage = if self.frame_review.is_some() {
                Target::Structure
            } else {
                Target::Frame
            };
            let (m, svg) = building::render(text, stage)?;
            let diagram = m
                .building
                .as_ref()
                .filter(|r| !r.levels.is_empty())
                .map(|_| svg.into_bytes());
            (m, diagram)
        } else {
            (build(&parse(text)?)?, None)
        };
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
                    || Ok(()),
                )?;
                "主体已批准，现为实体化预览。尚未交付。"
            }
            (Some(svg), None) => {
                output::publish(
                    work,
                    [state, image, geometry, (work.join(LEVELS), svg)],
                    || Ok(()),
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
                    || Ok(()),
                )?;
                "主体已批准，现为曲面实体预览。尚未交付。"
            }
            (None, None) => {
                output::publish(work, [state, image, geometry], || Ok(()))?;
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
        println!(
            "revision = {}\n可用 --measure 查询当前稿的几何关系，格式见 --measure-help。\n请对照规划图.svg 检查当前预览与实际格点，再执行 --review。",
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

// 所有动作共用程序旁的任务目录。调用方不能通过工作目录或文件名指定交付位置。
pub fn run(action: Action) -> Result<()> {
    let exe = std::env::current_exe()
        .and_then(fs::canonicalize)
        .map_err(|e| e.to_string())?;
    let root = exe.parent().ok_or("无法定位程序目录")?;
    let work = root.join(".svoxel");
    let out = root.join("output");
    let start = matches!(action, Action::Start);
    let missing = "请先执行 --start 获取说明和任务编号";
    if !output::plain_path(&work, true).map_err(|e| e.to_string())? {
        if !start {
            return Err(missing.into());
        }
        output::check_dir(&out, false).map_err(|e| e.to_string())?;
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
        decode(&read(&path, 64 << 20)?)?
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
        let Some(drawing) = &state.drawing else {
            println!("新任务请先比选方案并绘制规划图.svg。检查图纸后执行 --drawing，取得图号前不要编写几何数据。");
            return Ok(());
        };
        if drawing.check(root).is_err() {
            println!("当前图纸缺失或已改动，请恢复原图或执行 --drawing 提交新版。");
            return Ok(());
        }
        println!("drawing_id = {}", drawing.id);
        match (&state.plan, &state.draft) {
            (_, Some(d)) => println!(
                "当前待复核稿 {}，请对照规划图.svg 查看预览和几何记录后执行 --review。",
                d.revision
            ),
            (Some(_), None) => {
                println!("已提交方案。按说明执行 --preview。改图须重新 --drawing 和 --plan。")
            }
            _ => println!("图纸已接收。请按此图号完成转译，执行 --plan design.json。"),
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
        let d = state
            .draft
            .as_ref()
            .ok_or("请先执行 --preview，再查询当前稿")?;
        d.frame.unchanged("--preview")?;
        if plan.unified() && d.frame.text != state.plan.as_ref().unwrap().text {
            return Err("预览和统一设计版本不符".into());
        }
        // 只向标准输出返回点名的数据。此分支不写快照、不换稿号、不创建交付物。
        let response = crate::measure::run(
            &read(&file, 256 << 10)?,
            &d.revision,
            &d.frame.text,
            plan.unified(),
            state.frame_review.is_some(),
            state.previous.as_ref(),
        )?;
        println!("{response}");
        return Ok(());
    }
    let review = match action {
        Action::DesignPreview => {
            if !plan.unified() {
                return Err("原有线框流程请执行 --preview frame.json".into());
            }
            let source = state.plan.as_ref().unwrap();
            state.draft = Some(Draft {
                revision: new_id()?,
                frame: Source {
                    path: source.path.clone(),
                    text: source.text.clone(),
                },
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
                .is_some_and(|d| d.frame.text != frame.text)
            {
                state.remember()?;
            }
            state.draft = Some(Draft {
                revision: new_id()?,
                frame,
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
    state.draft.as_ref().unwrap().frame.unchanged("--preview")?;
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
            println!("已退回本稿。修改同一份设计，重新执行 --plan design.json 和 --preview。");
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
        state.frame_review = Some(review);
        state.draft.as_mut().unwrap().revision = new_id()?;
        let next = state.render(&plan)?;
        return state.show(&work, next, Some(preview));
    }
    let Preview { model, png, .. } = preview;
    // 终态与三件成果一并提交。写入、回读或目录核对失败则保留待审稿。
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
        || {
            state
                .drawing()
                .and_then(|d| d.check(root))
                .map_err(io::Error::other)?;
            output::check_dir(&out, true)
        },
    )?;
    for name in output::NAMES {
        println!("已核对  output/{name}");
    }
    println!("任务已结束。请执行 --verify，向用户提供已有规划图.svg、上述原件及必要说明。不要补画、另存副本或自行开启新任务。");
    Ok(())
}
