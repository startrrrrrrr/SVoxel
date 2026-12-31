//! 视口、协作状态、视图控件与底栏。
use super::*;

impl App {
    fn collaboration_status(&self, c: &Canvas, link: &crate::sync::Session, y: i32, w: i32) {
        let v = &link.monitor.view;
        let (bg, fg) = match v.connection {
            "已连接" => (MINT, ACCENT),
            "已断开" => (0xFDEBE6, 0xAD3927),
            "单次已验证" => (0xE8F2FF, 0x235A9B),
            _ => (GRAY, MUTED),
        };
        let x = SIDE + 20;
        pill(c, R(x, y, 103, 31), v.connection, bg, fg, 14);
        let busy = v.activity != "空闲";
        c.text(
            R(x + 119, y, 58, 31),
            v.activity,
            14,
            true,
            if busy { ACCENT } else { INK },
            LEFT,
        );
        c.text(R(x + 179, y, w - 465, 31), &v.last, 13, false, MUTED, LEFT);
        let right = SIDE + w;
        let granted = link.ws.book.grant.is_some();
        pill(
            c,
            R(right - 253, y, 103, 31),
            if granted {
                "区域已授权"
            } else {
                "仅预览"
            },
            if granted { 0xEAE9FF } else { GRAY },
            if granted { 0x5945A3 } else { INK },
            13,
        );
        if link.ws.head.candidate_id.is_some() {
            let count = link.ws.book.counts.unwrap_or_default().total();
            pill(
                c,
                R(right - 140, y, 120, 31),
                &format!("{count} 格待复核"),
                0xFFF1D3,
                0x8B5200,
                13,
            );
        } else {
            pill(c, R(right - 140, y, 120, 31), "无候选", GRAY, MUTED, 13);
        }
    }
    pub(super) fn model(&self, c: &Canvas, s: &Scene) {
        let p = &s.pair;
        let R(x, y, w, h) = self.viewport;
        c.text(
            R(x + 23, HEADER, w - 316, 57),
            &self.session.as_ref().map_or_else(
                || p.info.pair_id.clone(),
                |l| {
                    format!(
                        "{}   ·   r{}   /   #{}   ·   最近编辑 {}",
                        abbreviated(&l.ws.head.source_pair),
                        l.ws.head.rev,
                        l.ws.head.seq,
                        if l.ws.head.last_actor == "ai" {
                            "AI"
                        } else {
                            "人工"
                        }
                    )
                },
            ),
            if p.info.pair_id.len() > 26 { 14 } else { 17 },
            true,
            INK,
            LEFT,
        );
        if let Some(link) = self.session.as_ref() {
            self.collaboration_status(c, link, y - 42, w);
        }
        c.fill(R(x, y - 1, w, 1), STROKE);
        let [a, b, d] = p.info.schematic_offset;
        let label = format!(
            "{}   ·   {} 格   ·   原点 ({a}, {b}, {d})",
            dimensions(p),
            p.non_air
        );
        let size = (label.chars().count() as i32 * 7 + 30).min(w - 32);
        c.panel(R(x + 16, y + 14, size, 32), 7, 0xFFFFFF, 0xD8E2E9);
        c.text(
            R(x + 28, y + 14, size - 20, 32),
            &label,
            13,
            false,
            INK,
            LEFT,
        );
        if s.show_zones {
            let l = &p.info.levels[s.floor];
            let name = s
                .filter
                .map(|j| format!("{} · {}", l.regions[j].room, l.regions[j].function))
                .unwrap_or_else(|| "功能分区".into());
            c.text(
                R(x + 24, y + 50, w - 40, 27),
                &format!("{}  /  {}", l.id, name),
                14,
                true,
                ACCENT,
                LEFT,
            );
        }
        let (cx, cy) = (x + 58, y + h - 56);
        c.panel(R(cx - 44, cy - 44, 88, 88), 44, 0xF5F9FC, 0xD8E2E9);
        for (i, (letter, col)) in [("X", 0xCF5550), ("Y", 0x158666), ("Z", 0x3A72CB)]
            .into_iter()
            .enumerate()
        {
            let [u, v] = self.image.axes[i];
            let end = (cx + (23. * u) as i32, cy + (23. * v) as i32);
            c.line((cx, cy), end, col);
            c.line((cx + 1, cy), (end.0 + 1, end.1), col);
            c.text(
                R(cx + (32. * u) as i32 - 9, cy + (32. * v) as i32 - 9, 18, 18),
                letter,
                12,
                true,
                col,
                MID,
            );
        }
        c.text(
            R(x + 118, y + h - 39, w - 138, 29),
            "左键旋转    右键平移    滚轮缩放    单击拾取",
            13,
            false,
            0x486071,
            RIGHT,
        );
    }
    pub(super) fn controls(&mut self, c: &Canvas) {
        use Action::*;
        let s = self.scene.as_ref().unwrap();
        let v = s.view;
        let y = c.h - 110;
        let mut button = |a: R, tag: Action, txt: &str, on: bool| {
            let bg = if on {
                MINT
            } else if self.hover == Some(tag) {
                GRAY
            } else {
                PAPER
            };
            c.panel(a, 6, bg, if on { 0xA7DACC } else { STROKE });
            c.text(a, txt, 14, on, if on { ACCENT } else { INK }, MID);
            self.targets.push((a, tag));
        };
        button(
            R(c.w - 264, 76, 70, 33),
            Projection(false),
            "正交",
            !v.perspective,
        );
        button(
            R(c.w - 190, 76, 70, 33),
            Projection(true),
            "透视",
            v.perspective,
        );
        button(R(c.w - 106, 76, 86, 33), Reset, "复位", false);
        c.fill(R(SIDE, y, c.w - SIDE, 1), STROKE);
        for (i, t) in ["X", "Y", "Z"].iter().enumerate() {
            button(
                R(SIDE + 18 + i as i32 * 40, y + 18, 36, 34),
                Axis(i),
                t,
                i == v.axis,
            );
        }
        let (lo, hi) = s.range(v.axis);
        let text = format!(
            "{} {} {}",
            ["X", "Y", "Z"][v.axis],
            if v.single { "=" } else { "≤" },
            v.limit
        );
        c.text(R(SIDE + 141, y + 15, 114, 40), &text, 14, true, INK, MID);
        button(R(SIDE + 260, y + 19, 32, 32), Step(-1), "−", false);
        button(R(c.w - 226, y + 19, 32, 32), Step(1), "+", false);
        button(R(c.w - 176, y + 18, 80, 34), Single, "仅此层", v.single);
        button(R(c.w - 87, y + 18, 67, 34), Full, "全景", false);
        let x = SIDE + 310;
        let width = (c.w - 244 - x).max(20);
        let pos = x + width * (v.limit - lo) / (hi - lo).max(1);
        self.slider = R(x, y + 14, width, 42);
        self.targets.push((R(x - 8, y + 14, width + 16, 42), Slide));
        c.fill(R(x, y + 33, width, 4), STROKE);
        c.fill(R(x, y + 33, pos - x, 4), ACCENT);
        c.panel(R(pos - 8, y + 27, 16, 16), 8, ACCENT, ACCENT);
    }
    pub(super) fn status_bar(&mut self, c: &Canvas) {
        let y = c.h - 40;
        c.fill(R(0, y, c.w, 40), 0xF6F9FB);
        c.fill(R(0, y, c.w, 1), STROKE);
        let x = c.w - 323;
        let label = if self.mods.warning {
            "刷新 · 警告".to_owned()
        } else {
            format!("刷新 · {} 包", self.mods.jars)
        };
        for (rect, tool, text) in [
            (R(x, y + 5, 100, 30), Tool::ImportMod, "导入 MOD"),
            (
                R(x + 106, y + 5, 108, 30),
                Tool::RefreshMods,
                label.as_str(),
            ),
        ] {
            let active = !self.mods.busy && self.writing.is_none();
            let action = Action::Tool(tool);
            if active {
                self.targets.push((rect, action));
            }
            let warning = tool == Tool::RefreshMods && self.mods.warning;
            let (bg, fg) = if !active {
                (GRAY, MUTED)
            } else if self.hover == Some(action) {
                (ACCENT, PAPER)
            } else if warning {
                (0xFFF1D3, 0x8B5200)
            } else if tool == Tool::ImportMod {
                (MINT, ACCENT)
            } else {
                (0xE6EDF2, INK)
            };
            pill(c, rect, text, bg, fg, 13);
        }
        let message = if self.mods.busy {
            Some("正在读取模组资源…")
        } else {
            self.mods.message.as_ref().map(|(m, _)| m.as_str())
        };
        let Some(s) = &self.scene else {
            c.text(
                R(22, y, x - 40, 40),
                message.unwrap_or("尚未载入  ·  工作台不会写入原文件"),
                13,
                false,
                MUTED,
                LEFT,
            );
            return;
        };
        c.text(
            R(22, y, SIDE - 28, 40),
            if self.writing.is_some() {
                "正在保存，仍可查看模型"
            } else if let Some(error) = self
                .session
                .as_ref()
                .and_then(|l| l.preview_error.as_deref())
            {
                error
            } else if s.edit.pending() {
                "候选预览 · 尚未保留"
            } else if s.pair.opening_warning.is_some()
                && s.pair.info.status == svoxel::pair::Status::NeedsReview
            {
                "旧稿洞口已重算，请复核后另存"
            } else if !self.note.is_empty() {
                &self.note
            } else if s.pair.enhanced {
                "已核对投影与分区摘要"
            } else {
                "旧版配对 · 未绑定分区内容摘要"
            },
            13,
            false,
            if !s.edit.pending() && (!self.note.is_empty() || s.pair.enhanced) {
                ACCENT
            } else {
                0x916421
            },
            LEFT,
        );
        let msg = if let Some(a) = s.edit.area.as_ref().filter(|a| a.count() == 1) {
            let cell = a.bounds.min;
            format!(
                "X {}    Y {}    Z {}      {}",
                cell[0],
                cell[1],
                cell[2],
                s.pair.at(cell).unwrap_or(crate::editor::AIR)
            )
        } else if let Some(area) = &s.edit.area {
            let (lo, hi) = (area.bounds.min, area.bounds.max);
            if area.tiles.is_some() {
                format!(
                    "分区轮廓  {} 格    外接范围  {lo:?}  →  {hi:?}",
                    area.count()
                )
            } else {
                format!(
                    "范围  {lo:?}  →  {hi:?}      {} × {} × {} 格",
                    hi[0] - lo[0] + 1,
                    hi[1] - lo[1] + 1,
                    hi[2] - lo[2] + 1
                )
            }
        } else {
            "点选方块查看坐标与状态    ·    Shift + 单击第二格框选".into()
        };
        c.text(
            R(SIDE + 20, y, x - SIDE - 30, 40),
            message.unwrap_or(&msg),
            13,
            false,
            INK,
            LEFT,
        );
        c.text(
            R(c.w - 96, y, 75, 40),
            &format!("{:.0}%", s.view.zoom * 100.),
            13,
            true,
            MUTED,
            RIGHT,
        );
    }
}
