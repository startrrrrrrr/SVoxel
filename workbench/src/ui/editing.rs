//! 编辑工具栏、锁区选择和候选复核。
use super::*;

impl App {
    pub(super) fn toolbar(&mut self, c: &Canvas) {
        use Tool::*;
        let w = c.w;
        let Some(s) = &self.scene else {
            c.text(
                R(w - 306, 0, 280, HEADER),
                concat!("v", env!("CARGO_PKG_VERSION"), "    /    3D 工作台"),
                14,
                true,
                0xA9DAD0,
                RIGHT,
            );
            return;
        };
        let edit = &s.edit;
        let pending = self.has_candidate();
        let (back, next) = self.session.as_ref().map_or_else(
            || edit.depths(),
            |l| (l.ws.book.undo.len(), l.ws.book.redo.len()),
        );
        let fmt = |name: &str, n: usize| {
            if n == 0 {
                name.to_owned()
            } else {
                format!("{name} {n}")
            }
        };
        let mut top = |r: R, t: Tool, label: &str, on: bool, enabled: bool| {
            let bg = if !enabled {
                DARK
            } else if on {
                0x2E5463
            } else if t == CopyInvite {
                if self.hover == Some(Action::Tool(t)) {
                    0x087C76
                } else {
                    0x12605F
                }
            } else if self.hover == Some(Action::Tool(t)) {
                0x285164
            } else {
                DARK
            };
            if enabled {
                self.targets.push((r, Action::Tool(t)));
            }
            pill(
                c,
                r,
                label,
                bg,
                if !enabled {
                    0x77909F
                } else if on {
                    0x90F5D7
                } else {
                    0xE3EFF4
                },
                14,
            );
        };
        let narrow = w < 1030;
        top(
            if narrow {
                R(320, 14, 112, 36)
            } else {
                R(338, 14, 114, 36)
            },
            Tab(false),
            "文件与分区",
            !self.editing,
            true,
        );
        top(
            if narrow {
                R(436, 14, 90, 36)
            } else {
                R(458, 14, 98, 36)
            },
            Tab(true),
            "局部编辑",
            self.editing,
            true,
        );
        let copied = self
            .session
            .as_ref()
            .is_some_and(|s| s.copied_until.is_some());
        let x = if narrow { 532 } else { 566 };
        let invite = R(x, 14, (w - 316 - x).clamp(128, 148), 36);
        top(
            invite,
            CopyInvite,
            if copied {
                "已复制指令"
            } else {
                "复制 AI 接入指令"
            },
            copied,
            self.session.is_some() || !pending,
        );
        if w >= 1120 {
            let title = if pending {
                "待复核"
            } else if self.session.is_some() {
                "已共享"
            } else if edit.unsaved() {
                "未另存"
            } else {
                "工作稿"
            };
            c.text(
                R(718, 0, w - 1034, HEADER),
                &format!("{title}  r{}", edit.revision),
                13,
                false,
                if pending { 0xFFD18D } else { 0xB9DBE5 },
                MID,
            );
        }
        top(
            R(w - 308, 14, 79, 36),
            Undo,
            &fmt("撤销", back),
            false,
            !pending && back > 0,
        );
        top(
            R(w - 224, 14, 79, 36),
            Redo,
            &fmt("重做", next),
            false,
            !pending && next > 0,
        );
        let a = R(w - 131, 13, 110, 38);
        if !pending {
            self.targets.push((a, Action::Tool(Save)));
        }
        pill(
            c,
            a,
            "成对另存",
            if pending {
                0x284451
            } else if self.hover == Some(Action::Tool(Save)) {
                0x8FF2D2
            } else {
                0x61DEB9
            },
            if pending { 0x8FA5B3 } else { 0x103A37 },
            15,
        );
    }

    pub(super) fn edit_panel(&mut self, c: &Canvas) {
        use Tool::*;
        let s = self.scene.as_ref().unwrap();
        let e = &s.edit;
        let failed = self
            .session
            .as_ref()
            .and_then(|l| l.preview_error.as_deref());
        let idle = !e.pending() && failed.is_none() && self.writing.is_none();
        let mut button = |r: R, t: Tool, name: &str, active: bool, primary: bool| {
            let hover = Some(Action::Tool(t)) == self.hover;
            let bg = if !active {
                GRAY
            } else if primary {
                if hover {
                    0x056154
                } else {
                    ACCENT
                }
            } else if hover {
                MINT
            } else {
                PAPER
            };
            let fg = if !active {
                0x95A6B4
            } else if primary {
                PAPER
            } else {
                INK
            };
            c.panel(
                r,
                7,
                bg,
                if !active || primary {
                    bg
                } else if hover {
                    ACCENT
                } else {
                    0xC9D8E2
                },
            );
            c.text(r, name, 14, primary, fg, MID);
            if active {
                self.targets.push((r, Action::Tool(t)));
            }
        };
        c.text(R(21, 79, 130, 30), "三维选区", 18, true, INK, LEFT);
        let n = e.locks.len();
        button(
            R(181, 78, 107, 31),
            Locks,
            &format!("锁区列表  {n}"),
            n > 0 && idle,
            false,
        );
        let has = e.area.is_some();
        c.panel(R(20, 120, 268, 71), 8, GRAY, STROKE);
        if let Some(a) = &e.area {
            let [x, y, z] = a.bounds.min;
            let [u, v, w] = a.bounds.max;
            let range = |i, j| {
                if i == j {
                    format!("{i}")
                } else {
                    format!("{i}~{j}")
                }
            };
            c.text(
                R(33, 126, 168, 26),
                &format!("{}  ·  {} 格", a.name, a.count()),
                14,
                true,
                INK,
                LEFT,
            );
            c.text(
                R(33, 153, 244, 30),
                &format!(
                    "X {}    Y {}    Z {}",
                    range(x, u),
                    range(y, v),
                    range(z, w)
                ),
                13,
                false,
                MUTED,
                LEFT,
            );
            button(R(222, 126, 55, 26), Clear, "清除", true, false);
        } else {
            c.text(
                R(33, 127, 243, 26),
                "单击选格，Shift + 单击框选",
                14,
                true,
                INK,
                LEFT,
            );
            c.text(
                R(33, 154, 239, 26),
                "修改空气格可直接输入三维坐标",
                13,
                false,
                MUTED,
                LEFT,
            );
        }
        button(R(20, 201, 129, 33), Bounds, "设置坐标", true, false);
        button(
            R(159, 201, 129, 33),
            Room,
            "按分区选取",
            s.filter.is_some(),
            false,
        );
        button(R(20, 243, 129, 34), Protect, "锁定这里", idle && has, false);
        let only = e.locks.iter().find(|l| l.only);
        button(
            R(159, 243, 129, 34),
            Only,
            if only.is_some() {
                "已限制范围"
            } else {
                "只改这里"
            },
            idle && has && only.is_none(),
            false,
        );
        let message = if let Some(l) = only {
            format!("仅允许修改 {} 格  ·  保护优先", l.area.count())
        } else if n != 0 {
            format!("已保护 {n} 个范围，含区内空气")
        } else {
            "未设限制  ·  保护范围包含空气".into()
        };
        c.text(
            R(22, 283, 267, 24),
            &message,
            13,
            false,
            if n == 0 { MUTED } else { ACCENT },
            LEFT,
        );
        c.fill(R(0, 318, SIDE - 1, 1), STROKE);
        c.text(R(21, 330, 135, 30), "局部修改", 17, true, INK, LEFT);
        c.text(
            R(135, 330, 153, 30),
            "先预览，再整笔保留",
            13,
            false,
            MUTED,
            RIGHT,
        );
        let single = e.area.as_ref().is_none_or(|a| a.count() == 1);
        button(
            R(20, 371, 129, 35),
            Paint,
            if single {
                "修改方块"
            } else {
                "批量填充"
            },
            has && idle,
            false,
        );
        button(R(159, 371, 129, 35), Erase, "设为空气", has && idle, false);
        button(
            R(20, 416, 268, 37),
            ImportPatch,
            "导入修改清单  .json",
            idle,
            idle,
        );
        if let Some(error) = failed {
            c.text(
                R(20, 463, 270, 29),
                "候选不可用 · 已提交稿只读",
                15,
                true,
                0xBE5745,
                LEFT,
            );
            c.text(R(20, 494, 270, 30), error, 13, false, MUTED, LEFT);
            button(R(20, 534, 129, 38), RetryPreview, "补齐后重试", true, true);
            button(R(159, 534, 129, 38), Discard, "放弃候选", true, false);
        } else if let Some(count) = e.counts() {
            c.text(
                R(21, 465, 264, 28),
                &format!(
                    "{}  ·  {} 格",
                    if self
                        .session
                        .as_ref()
                        .is_some_and(|l| l.ws.book.candidate_actor.as_deref() == Some("ai"))
                    {
                        "AI 候选"
                    } else {
                        "候选差异"
                    },
                    count.total()
                ),
                15,
                true,
                INK,
                LEFT,
            );
            for (i, (name, n, col)) in [
                ("新增", count.add, ACCENT),
                ("删除", count.remove, 0xBE5745),
                ("替换", count.replace, 0xAD6C15),
            ]
            .into_iter()
            .enumerate()
            {
                let x = 20 + i as i32 * 93;
                c.fill(R(x, 501, 4, 16), col);
                c.text(
                    R(x + 10, 494, 75, 30),
                    &format!("{name} {n}"),
                    14,
                    true,
                    col,
                    LEFT,
                );
            }
            button(R(20, 534, 129, 38), Accept, "保留修改", true, true);
            button(R(159, 534, 129, 38), Discard, "放弃候选", true, false);
        } else {
            c.panel(R(20, 471, 268, 92), 8, GRAY, GRAY);
            c.text(R(32, 477, 243, 26), "工作副本", 14, true, INK, LEFT);
            c.text(
                R(32, 504, 245, 23),
                "Ctrl + Z 撤销     Ctrl + Y 重做",
                13,
                false,
                MUTED,
                LEFT,
            );
            c.text(
                R(32, 528, 245, 23),
                "Ctrl + S 成对另存到新目录",
                13,
                false,
                MUTED,
                LEFT,
            );
        }
        if c.h >= 680 {
            c.fill(R(0, 588, SIDE - 1, 1), STROKE);
            c.text(
                R(21, 599, 115, 32),
                status(s.pair.info.status),
                14,
                true,
                MUTED,
                LEFT,
            );
            if s.pair.info.status == Status::NeedsReview {
                button(R(150, 597, 138, 34), Confirm, "确认分区可用", idle, false);
            } else {
                c.text(
                    R(110, 599, 177, 32),
                    "保留原始文件",
                    13,
                    false,
                    MUTED,
                    RIGHT,
                );
            }
        }
        if c.h > 735 {
            c.text(
                R(21, 645, 265, 26),
                "在“文件与分区”中选中房间，",
                13,
                false,
                MUTED,
                LEFT,
            );
            c.text(
                R(21, 670, 265, 26),
                "再用“按分区选取”指定上下高度。",
                13,
                false,
                MUTED,
                LEFT,
            );
        }
    }
}
