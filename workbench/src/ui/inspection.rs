//! 载入建筑文件对和查看楼层、功能分区。
use super::*;

impl App {
    pub(super) fn sources(&mut self, c: &Canvas) {
        c.text(R(22, 80, 180, 31), "导入文件", 18, true, INK, LEFT);
        let slots = &self.import.paths;
        if slots.iter().any(Option::is_some) {
            let a = R(236, 82, 54, 30);
            self.targets.push((a, Action::Cancel));
            c.text(a, "清空", 14, false, ACCENT, RIGHT);
        }
        for (i, slot) in slots.iter().enumerate() {
            let y = 123 + 78 * i as i32;
            let action = Action::Choose(i);
            let a = R(20, y, SIDE - 40, 66);
            self.targets.push((a, action));
            let active = self.hover == Some(action);
            c.panel(
                a,
                9,
                if active { 0xF2FBF9 } else { PAPER },
                if active { ACCENT } else { 0xCEDBE5 },
            );
            c.panel(
                R(31, y + 14, 38, 38),
                8,
                if i == 0 { MINT } else { 0xEAF1FF },
                if i == 0 { MINT } else { 0xEAF1FF },
            );
            if i == 0 {
                c.cube(50, y + 33, 11, [0x47BFA5, 0x198F7C, 0x126B63]);
            } else {
                for (u, v, t) in [
                    (0, 0, 0x506FB2),
                    (10, 0, 0x7C9DDB),
                    (0, 10, 0x7C9DDB),
                    (10, 10, 0x506FB2),
                ] {
                    c.panel(R(41 + u, y + 24 + v, 8, 8), 2, t, t);
                }
            }
            let (title, file) = if i == 0 {
                ("导入建筑 .schem", "选择建筑投影")
            } else {
                ("导入功能分区", "选择 .regions.json")
            };
            let f = slot
                .as_deref()
                .and_then(|p| p.file_name())
                .map(|s| s.to_string_lossy());
            c.text(R(81, y + 8, 175, 26), title, 15, true, INK, LEFT);
            c.text(
                R(81, y + 33, 175, 23),
                f.as_deref().unwrap_or(file),
                13,
                false,
                if f.is_some() { ACCENT } else { MUTED },
                LEFT,
            );
            c.text(R(256, y + 17, 24, 29), "›", 22, false, MUTED, MID);
        }
        let mut ok = false;
        let (first, second, color) = match &self.import.result {
            Some(Ok(p)) => {
                ok = true;
                (
                    format!("同稿  {}", abbreviated(&p.info.pair_id)),
                    format!(
                        "{}   ·   {}   ·   {}",
                        status(p.info.status),
                        dimensions(p),
                        if p.opening_warning.is_some() {
                            "洞口需复核"
                        } else if p.enhanced {
                            "双向核对"
                        } else {
                            "旧版配对"
                        }
                    ),
                    ACCENT,
                )
            }
            Some(Err(reason)) => ("核对未通过".into(), reason.to_string(), 0xB64837),
            None => match slots {
                [None, None] if self.scene.is_some() => (
                    "当前建筑已载入".into(),
                    "选择另一对文件即可切换建筑".into(),
                    ACCENT,
                ),
                [None, None] => (
                    "等待选择文件".into(),
                    "当前视图会保留到下一次载入".into(),
                    MUTED,
                ),
                [Some(_), None] => (
                    "还需要功能分区".into(),
                    "请选择同一稿的 .regions.json".into(),
                    MUTED,
                ),
                [None, Some(_)] => (
                    "还需要建筑投影".into(),
                    "请选择同一稿的 .schem".into(),
                    MUTED,
                ),
                _ => (
                    "正在核对文件…".into(),
                    "核对稿号、摘要和空间坐标".into(),
                    ACCENT,
                ),
            },
        };
        c.text(R(23, 278, 263, 23), &first, 14, true, color, LEFT);
        c.text(R(23, 302, 263, 22), &second, 13, false, color, LEFT);
        let a = R(20, 337, SIDE - 40, 44);
        if ok {
            self.targets.push((a, Action::Load));
        }
        pill(
            c,
            a,
            "载入这一对",
            if ok {
                if self.hover == Some(Action::Load) {
                    0x086455
                } else {
                    ACCENT
                }
            } else {
                0xE7EDF2
            },
            if ok { PAPER } else { 0x8295A4 },
            16,
        );
        c.fill(R(0, 402, SIDE, 1), STROKE);
    }
    pub(super) fn levels(&mut self, c: &Canvas) {
        self.zone_area = R(0, 404, SIDE, c.h - 444);
        c.text(R(22, 416, 164, 34), "功能分区", 18, true, INK, LEFT);
        let Some(s) = &mut self.scene else {
            c.text(
                R(22, 455, 265, 28),
                "载入后可查看楼层与用途",
                14,
                false,
                MUTED,
                LEFT,
            );
            return;
        };
        let state = s.pair.info.status;
        let (bg, fg) = match state {
            Status::Ready => (MINT, ACCENT),
            Status::Unassigned => (GRAY, MUTED),
            Status::NeedsReview => (0xFFF0D6, 0x96601C),
        };
        if state == Status::NeedsReview && !s.edit.pending() {
            let a = R(155, 418, 132, 28);
            self.targets.push((a, Action::Tool(Tool::Confirm)));
            pill(c, a, "待复核 · 确认分区", bg, fg, 13);
        } else {
            pill(c, R(218, 418, 69, 28), status(state), bg, fg, 13);
        }
        let ls = &s.pair.info.levels;
        let Some(l) = ls.get(s.floor) else {
            c.text(
                R(22, 457, 264, 28),
                "这栋建筑没有提供房间用途。",
                14,
                false,
                MUTED,
                LEFT,
            );
            c.text(
                R(22, 484, 264, 28),
                "点选一格后按住 Shift 再点另一格",
                14,
                false,
                MUTED,
                LEFT,
            );
            c.text(
                R(22, 509, 264, 28),
                "可以查看两点之间的框选范围。",
                14,
                false,
                MUTED,
                LEFT,
            );
            return;
        };
        let a = R(20, 462, 268, 38);
        c.panel(a, 7, GRAY, STROKE);
        c.text(
            R(61, 462, 186, 38),
            &format!("{}    Y = {}", l.id, l.y),
            14,
            true,
            INK,
            MID,
        );
        if ls.len() > 1 {
            for (x, k, t) in [(20, -1, "‹"), (248, 1, "›")] {
                let a = R(x, 462, 40, 38);
                self.targets.push((a, Action::Floor(k)));
                c.text(a, t, 22, true, ACCENT, MID);
            }
        }
        self.rows = ((c.h - 593) / 34).max(1) as usize;
        let max = l.regions.len().saturating_sub(self.rows);
        s.first_region = s.first_region.min(max);
        let a = R(22, 506, 118, 31);
        self.targets.push((a, Action::Zones));
        c.text(
            a,
            if s.show_zones {
                "关闭分区着色"
            } else {
                "按分区查看"
            },
            14,
            true,
            ACCENT,
            LEFT,
        );
        if max > 0 {
            for (x, d, sign) in [(207, -1, "↑"), (246, 1, "↓")] {
                let a = R(x, 505, 38, 32);
                self.targets.push((a, Action::Page(d)));
                c.text(a, sign, 16, true, ACCENT, MID);
            }
        } else {
            c.text(
                R(172, 504, 113, 34),
                &format!("共 {} 个区域", l.regions.len()),
                13,
                false,
                MUTED,
                RIGHT,
            );
        }
        for (k, (i, r)) in l
            .regions
            .iter()
            .enumerate()
            .skip(s.first_region)
            .take(self.rows)
            .enumerate()
        {
            let y = 541 + k as i32 * 34;
            let a = R(20, y, 268, 32);
            let action = Action::Region(i);
            self.targets.push((a, action));
            if s.filter == Some(i) || self.hover == Some(action) {
                c.panel(a, 5, GRAY, GRAY);
            }
            c.panel(
                R(26, y + 10, 12, 12),
                3,
                ZONE[i % ZONE.len()],
                ZONE[i % ZONE.len()],
            );
            c.text(R(49, y, 161, 32), &r.function, 14, false, INK, LEFT);
            c.text(
                R(205, y, 76, 32),
                &format!("{} 格", r.cells.len()),
                13,
                false,
                MUTED,
                RIGHT,
            );
        }
    }
}
