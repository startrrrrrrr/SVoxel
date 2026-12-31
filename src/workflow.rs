mod drawing;
mod handoff;
mod keywords;
use crate::building::{self, Target};
use drawing::Drawing;
pub(crate) use keywords::check_local;
// 任务目录保存设计快照和阶段意见。空间取舍由外部设计者复核。
use crate::{build, edits, output, parse, Model, Result};
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

pub const GUIDE: &str = include_str!("../使用说明.md");
pub const MEASURE_GUIDE: &str = include_str!("../几何测量.md");
pub(crate) const STATE: &str = "SVoxel_flow.json";
pub(crate) const PREVIEW: &str = "SVoxel_flow.png";
pub(crate) const GEOMETRY: &str = "SVoxel_flow.geometry.json";
const DESIGN_NEXT: &str = "第 8 步，除用户明确要求白模外，先用 --blocks 查原版和 mod_namespaces 中的模组，用 --block 核对候选和最终状态。按风格自主选材，在 plan 中记录候选与取舍。第 9 步，按图转译，写明各构件 block、本次 session 和 drawing_id，再执行 --plan design.json。";
const REVIEW_NEXT: &str = "请对照规划图.svg、预览和实际格点核对空间、用料与方向，白模核对统一用料。局部修补用 --measure 的 cell 查询原状态，再用 revise 和 block_edits 提交单格修改，新稿须复核。在 reason 中写明本稿实测结果，再执行 --review。";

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
#[serde(deny_unknown_fields)]
struct Review {
    revision: String,
    decision: Decision,
    reason: String,
    #[serde(
        default,
        deserialize_with = "edits::read",
        skip_serializing_if = "Vec::is_empty"
    )]
    block_edits: Vec<edits::Edit>,
}

// 保存本次实际使用的内容。只比较副本、输入和预览是否一致，不给设计打分。
#[derive(Clone, PartialEq, Serialize, Deserialize)]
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    block_revisions: Vec<edits::Batch>,
    // 批准后禁止重做设计。交付完成还要核对建筑库，旧版实体归档可能没有工作台副本。
    #[serde(default)]
    require_pair: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    delivery_seal: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    approved_query: Option<String>,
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
                block_revisions: self.block_revisions.clone(),
            });
        }
        Ok(())
    }

    // 换图、换几何或普通退回时，旧坐标不自动套用到新设计。
    // 只修订楼层或曲面时，已批准的线框及其逐格修订仍然有效。
    fn discard_edits(&mut self, keep_wire: bool) {
        let before = self.block_revisions.len();
        self.block_revisions
            .retain(|batch| keep_wire && batch.stage == Target::Frame);
        if before != self.block_revisions.len() {
            println!(
                "已撤下 {} 轮单格修订，请按新稿核对对应位置。",
                before - self.block_revisions.len()
            );
        }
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
        self.discard_edits(false);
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
        output::publish(work, &[(work.join(STATE), encode(self)?)], || Ok(()))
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
            block_revisions: &self.block_revisions,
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
            &self.block_revisions,
            self.previous.as_ref(),
        )
    }

    fn matches_prior(&self, prior: &Path) -> Result<bool> {
        let mut previous = Self::load(prior)?;
        if previous.approved.is_some() {
            return Ok(false);
        }
        previous.require_pair = self.require_pair;
        let mut current = serde_json::to_value(self).map_err(|e| e.to_string())?;
        current["approved"] = serde_json::Value::Null;
        current.as_object_mut().unwrap().remove("delivery_seal");
        current.as_object_mut().unwrap().remove("approved_query");
        Ok(serde_json::to_value(previous).map_err(|e| e.to_string())? == current)
    }
    fn verify(&self, task: &handoff::Task, out: &Path, install: bool) -> Result<()> {
        let review = self.approved.as_ref().ok_or("任务尚未批准，没有正式成果")?;
        let work = task.root.join(".svoxel");
        let pending = work.join(".SVoxel_flow.pending");
        // 目录本身不能证明交付中断。须找到同一任务、同一批准前草稿的真实备份。
        let prior = pending.join("old.3");
        let interrupted = output::plain_path(&pending, true).map_err(|e| e.to_string())?
            && output::plain_path(&prior, false).map_err(|e| e.to_string())?
            && self.matches_prior(&prior)?;
        let plan = self.plan(false)?;
        let archive = task.destination(&self.session)?;
        let (model, svg) = match self.reconstruct(&plan, true) {
            Ok(pair) => pair,
            Err(e) if !install && !interrupted => {
                // 本机缺少材料时仍检查已有文件。此分支永远不补交、不返回完整核验成功。
                let status = handoff::verify_stored(task, &archive, self, out);
                let files = match status {
                    Ok(()) if self.delivery_seal.is_some() => "已有文件与批准清单一致".to_owned(),
                    Ok(()) => "已有文件与清单一致，旧任务缺少批准摘要".to_owned(),
                    Err(problem) => format!("已有文件核对失败，{problem}"),
                };
                return Err(format!("{files}。本机无法重新生成，{e}"));
            }
            Err(e) => return Err(e),
        };
        let levels = (!svg.is_empty()).then_some(svg.as_bytes());
        let expected = self.delivery(&model, &plan, model.preview()?)?;
        let artifacts = output::artifacts(out, expected);
        if install {
            output::resume(&work, out, &artifacts).map_err(|e| format!("不能恢复批准记录，{e}"))?;
        }
        output::check_dir(out, true).map_err(|e| e.to_string())?;
        for (path, bytes) in &artifacts {
            if !output::matches(path, bytes) {
                return Err(format!(
                    "{} 与批准稿不一致。未改动任何成果。",
                    path.display()
                ));
            }
        }
        let delivery = handoff::Delivery {
            model: &model,
            levels,
            artifacts: &artifacts,
        };
        let verify = || -> io::Result<()> {
            if !output::plain_path(&task.library, true)? || !output::plain_path(&archive, true)? {
                // 只有事务中断留下的证据才允许自动补交，避免重新生成用户已移走的归档。
                if !interrupted {
                    return Err(io::Error::other("建筑库目录缺失，请检查是否已移动归档"));
                }
                handoff::prepare(task, &archive, self, delivery)?.publish(&archive)?;
                println!("已按同一批准稿补齐建筑库归档，保留中断备份。");
            }
            handoff::verify(task, &archive, self, Some(delivery))
        };
        verify().map_err(|e| {
            format!("三份正式成果已核对，建筑库未通过核验，{e}。请保留原件与暂存目录")
        })?;
        if interrupted {
            // 归档和三个原件都已核实。保留备份但取消中断标记，后续可正常移动归档。
            fs::rename(
                &pending,
                work.join(format!(".SVoxel_flow.recovered-{}", new_id()?)),
            )
            .map_err(|e| format!("交付已核对，归档备份标记失败，{e}"))?;
        }
        println!(
            "核对通过。规划图、三份正式成果及建筑库均与批准稿 {} 一致。任务已结束。",
            review.revision
        );
        Ok(())
    }
}

#[derive(Serialize)]
struct Record<'a> {
    #[serde(flatten)]
    geometry: &'a Model,
    #[serde(skip_serializing_if = "<[edits::Batch]>::is_empty")]
    block_revisions: &'a [edits::Batch],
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
pub(crate) const WIRE: &str = "SVoxel_wire.png";
pub(crate) const WIRE_GEOMETRY: &str = "SVoxel_wire.geometry.json";
pub(crate) const LEVELS: &str = "SVoxel_levels.svg";
impl Flow {
    fn reconstruct(&self, plan: &Plan, draw_sheet: bool) -> Result<(Model, String)> {
        let text = self.draft_text()?;
        let stage = if self.frame_review.is_some() {
            Target::Structure
        } else {
            Target::Frame
        };
        let (mut model, svg) = if plan.unified() {
            building::render(text, stage, draw_sheet)?
        } else {
            (build(&parse(text)?)?, String::new())
        };
        edits::apply(
            &mut model,
            &self.block_revisions,
            stage == Target::Structure,
        )?;
        Ok((model, svg))
    }

    fn render(&self, plan: &Plan) -> Result<Preview> {
        let (model, svg) = self.reconstruct(plan, true)?;
        let levels = (!svg.is_empty()).then(|| svg.into_bytes());
        self.preview(plan, model, levels)
    }

    fn preview(&self, plan: &Plan, model: Model, levels: Option<Vec<u8>>) -> Result<Preview> {
        let draft = self.draft.as_ref().ok_or("请先执行 --preview")?;
        let png = model.preview()?;
        let facts = encode(&Record {
            geometry: &model,
            block_revisions: &self.block_revisions,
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
        // 快照、分层图与预览按统一顺序进入同一笔事务，缺失的可选件不占位。
        let has_levels = p.levels.is_some();
        let mut files = vec![
            (work.join(STATE), encode(self)?),
            (work.join(PREVIEW), p.png),
            (work.join(GEOMETRY), p.facts),
        ];
        if let Some(svg) = p.levels {
            files.push((work.join(LEVELS), svg));
        }
        let stage = if let Some(wire) = first {
            files.extend([
                (work.join(WIRE), wire.png),
                (work.join(WIRE_GEOMETRY), wire.facts),
            ]);
            if has_levels {
                "主体已批准，现为实体化预览。尚未交付。"
            } else {
                "主体已批准，现为曲面实体预览。尚未交付。"
            }
        } else {
            match p.model.building.as_ref() {
                Some(b) if b.stage == Target::Structure => {
                    if has_levels {
                        "实体化预览"
                    } else {
                        "曲面实体预览"
                    }
                }
                Some(_) => "主体线框预览",
                None => "主体线框预览。仅交付基本线框，不得另做额外版本。",
            }
        };
        output::publish(work, &files, || Ok(()))?;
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

    fn revise_blocks(
        &mut self,
        work: &Path,
        plan: &Plan,
        review: Review,
        preview: Preview,
    ) -> Result<()> {
        let Preview {
            mut model,
            levels,
            png,
            ..
        } = preview;
        let mut batch = edits::Batch {
            stage: if self.frame_review.is_some() {
                Target::Structure
            } else {
                Target::Frame
            },
            revision: review.revision,
            reason: review.reason,
            block_edits: review.block_edits,
        };
        batch.prepare(&model)?;
        // 当前稿刚通过预览文件核对。只应用本轮指定的坐标，无需再构面或转译设计。
        edits::apply(
            &mut model,
            std::slice::from_ref(&batch),
            self.frame_review.is_some(),
        )?;
        let count = batch.block_edits.len();
        let applied = serde_json::json!(batch.block_edits);
        let revision = new_id()?;
        let frame = self.draft.as_ref().and_then(|d| d.frame.clone());
        self.remember()?;
        self.block_revisions.push(batch);
        if encode(&self.block_revisions)?.len() > 4 << 20 {
            return Err("累计单格修订记录超过 4 MiB，请改用设计参数修订".into());
        }
        self.draft = Some(Draft { revision, frame });
        // 与普通预览共用原子发布。重绘或写入失败时，磁盘仍指向修改前的待审稿。
        let next = self.preview(plan, model, levels)?;
        let hidden = next.png == png;
        self.show(work, next, None)?;
        println!("applied_block_edits = {applied}");
        if hidden {
            println!("本次预览图未变化。内部遮挡、同色或方向变化可能在当前视角不可见，请核实实际方块状态。");
        }
        println!("本轮已修订 {count} 格，尚未交付。请用 cell 和 changes 复查新稿，使用新 revision 提交复核。");
        Ok(())
    }

    fn register(&mut self, file: PathBuf, work: &Path) -> Result<()> {
        let incoming = Source::open(file)?;
        keywords::check(&incoming.text, false)?;
        let p: Plan = decode(&incoming.text)?;
        if p.drawing_id != self.drawing()?.id {
            return Err("本次设计缺少有效 drawing_id，须填写当前 --drawing 返回的图号。".into());
        }
        let earlier = self.plan.as_ref().map(|_| self.plan(false)).transpose()?;
        if earlier.as_ref().is_some_and(|old| old.schema != p.schema) {
            return Err("同一图稿不能切换设计协议，请保留原 schema。".into());
        }
        let mut keep = false;
        if p.unified() {
            // 新稿始终独立校验。旧稿的任务类型不依赖已卸载的模组。
            let new = building::resolve(&incoming.text)?;
            if let Some(prev) = &self.plan {
                #[derive(Deserialize)]
                struct Goal {
                    target: Target,
                }
                if decode::<Goal>(&prev.text)?.target != new.target {
                    return Err("同一图号不能切换 target，请保留原目标或另开项目。".into());
                }
                if self.frame_review.is_some() && earlier.as_ref() == Some(&p) {
                    match building::resolve(&prev.text) {
                        Ok(old) => keep = encode(&new.frame)? == encode(&old.frame)?,
                        Err(e) => eprintln!("旧稿无法复算，不能继承批准记录，请重新复核线框。{e}"),
                    }
                }
            }
        }
        // 重新登记时识别等义排版。对象键无序，数组仍有序。批准时原件的一致性检查仍逐字节执行。
        let same = match &self.plan {
            Some(prev) if p.unified() && !self.block_revisions.is_empty() => {
                prev.text == incoming.text
                    || decode::<serde_json::Value>(&prev.text)?
                        == decode::<serde_json::Value>(&incoming.text)?
            }
            _ => false,
        };
        // 只预检本次会继承的修订。确实缺材时先独立保存原稿，失败不得清空批准或人工修订。
        let mut reset = false;
        if (same || keep) && !self.block_revisions.is_empty() {
            if let Err(e) = edits::check_materials(&self.block_revisions, same && keep) {
                use std::io::Write;
                let backup = work.join(format!("SVoxel_before_replan-{}.json", new_id()?));
                let data = encode(self)?;
                fs::File::create_new(&backup)
                    .and_then(|mut f| {
                        f.write_all(&data)?;
                        f.sync_all()
                    })
                    .map_err(|err| format!("无法保留修订前原稿，登记已取消，{err}"))?;
                eprintln!(
                    "{e}。本次重新登记已保留原稿 {}，重新进入线框复核。",
                    backup.display()
                );
                keep = false;
                reset = true;
            }
        }
        self.remember()?;
        if !same || reset {
            self.discard_edits(keep);
        }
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

pub(crate) fn new_id() -> Result<String> {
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
    output::recover(&work).map_err(|e| format!("无法恢复中断的任务，{e}"))?;
    let path = work.join(STATE);
    // 最终四件组按顺序安装，最后一个是批准记录。进程可能停在原记录被备份后。
    if matches!(action, Action::Verify)
        && !output::plain_path(&path, false).map_err(|e| e.to_string())?
    {
        let pending = work.join(".SVoxel_flow.pending");
        let prior = pending.join("old.3");
        let next = pending.join("new.3");
        if output::plain_path(&pending, true).map_err(|e| e.to_string())?
            && output::plain_path(&prior, false).map_err(|e| e.to_string())?
            && output::plain_path(&next, false).map_err(|e| e.to_string())?
        {
            let previous = Flow::load(&next)?;
            if previous.approved.is_none() || !previous.matches_prior(&prior)? {
                return Err("中断前后的批准记录不一致，请保留现场".into());
            }
            previous.drawing()?.check(root)?;
            return previous.verify(&task, &out, true);
        }
    }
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
            block_revisions: vec![],
            approved: None,
            require_pair: false,
            delivery_seal: None,
            approved_query: None,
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
        return state.verify(&task, &out, false);
    }
    if state.approved.is_some() {
        return Err("该稿已批准，请执行 --verify 核对正式成果与建筑库交付状态。".into());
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
                state.discard_edits(false);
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
            if !r.block_edits.is_empty() && matches!(r.decision, Decision::Approve) {
                return Err(
                    "approve 不能同时修改方块。请先用 revise 提交 block_edits，复核新稿后再批准。"
                        .into(),
                );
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
        if !review.block_edits.is_empty() {
            return state.revise_blocks(&work, &plan, review, preview);
        }
        state.remember()?;
        state.discard_edits(state.frame_review.is_some());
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
        state.wire_sha256 = Some(crate::sha256(&preview.png));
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
    state.require_pair = model
        .building
        .as_ref()
        .is_some_and(|b| b.stage == Target::Structure);
    let delivered = state.delivery(&model, &plan, png)?;
    if !output::plain_path(&out, true).map_err(|e| e.to_string())? {
        fs::create_dir(&out).map_err(|e| format!("无法创建 output，{e}"))?;
    }
    output::check_dir(&out, false).map_err(|e| e.to_string())?;
    state.approved_query = handoff::query(root).unwrap_or_else(|e| {
        eprintln!("未归档可选测量，{e}");
        None
    });
    let files = output::artifacts(&out, delivered);
    let delivery = handoff::Delivery {
        model: &model,
        levels: levels.as_deref(),
        artifacts: &files,
    };
    let pending = handoff::prepare(&task, &archive, &state, delivery).map_err(|e| e.to_string())?;
    if !pending.measured {
        state.approved_query = None;
    }
    state.delivery_seal = Some(pending.seal.clone());
    let [schem, image, audit] = files;
    output::publish(
        &work,
        &[schem, image, audit, (work.join(STATE), encode(&state)?)],
        || {
            state
                .drawing()
                .and_then(|d| d.check(root))
                .map_err(io::Error::other)?;
            output::check_dir(&out, true)?;
            pending.publish(&archive)
        },
    )?;
    println!("建筑归档  {}", archive.join("manifest.json").display());
    for name in output::NAMES {
        println!("已核对  output/{name}");
    }
    println!("任务已结束。请执行 --verify，向用户提供已有规划图.svg、上述原件及必要说明。不要补画、另存副本或自行开启新任务。");
    Ok(())
}
