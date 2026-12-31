//! 对话框可能触发嵌套窗口消息。只在读写模型的短时间内借用 App。
use super::{
    alert, app, dialog,
    editor::{self, Area, Result},
    scene::Scene,
    ui::Tool,
    wide,
};
use crate::workspace::{Change, Workspace};
use std::ptr::null;
use windows_sys::Win32::{
    Foundation::*, System::LibraryLoader::GetModuleHandleW, UI::WindowsAndMessaging::*,
};

struct Request<'a> {
    title: &'a str,
    hint: &'a str,
    value: String,
}
unsafe extern "system" fn prompt(d: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    match msg {
        WM_INITDIALOG => {
            SetWindowLongPtrW(d, GWLP_USERDATA, lp);
            let r = &*(lp as *const Request);
            SetWindowTextW(d, wide(r.title).as_ptr());
            SetDlgItemTextW(d, 101, wide(r.hint).as_ptr());
            SetDlgItemTextW(d, 102, wide(&r.value).as_ptr());
            1
        }
        WM_COMMAND if wp as u16 == IDOK as u16 => {
            let r = GetWindowLongPtrW(d, GWLP_USERDATA) as *mut Request;
            if r.is_null() {
                return 0;
            }
            let n = GetWindowTextLengthW(GetDlgItem(d, 102));
            if n > 1500 {
                alert(d, "输入过长");
                return 1;
            }
            let mut buf = vec![0; n as usize + 1];
            let k = GetDlgItemTextW(d, 102, buf.as_mut_ptr(), n + 1);
            (*r).value = String::from_utf16_lossy(&buf[..k as usize])
                .trim()
                .to_owned();
            EndDialog(d, 1);
            1
        }
        WM_CLOSE => {
            EndDialog(d, 0);
            1
        }
        WM_COMMAND if wp as u16 == IDCANCEL as u16 => {
            EndDialog(d, 0);
            1
        }
        _ => 0,
    }
}

unsafe fn input(w: HWND, title: &str, hint: &str, value: String) -> Option<String> {
    let mut r = Request { title, hint, value };
    match DialogBoxParamW(
        GetModuleHandleW(null()),
        201usize as *const u16,
        w,
        Some(prompt),
        (&mut r as *mut Request) as isize,
    ) {
        1 => Some(r.value),
        -1 => {
            alert(
                w,
                "未找到工作台输入窗口资源，请使用包含版本资源的 Windows 构建。",
            );
            None
        }
        _ => None,
    }
}
fn coords(input: &str) -> Result<Vec<i32>> {
    input
        .split(|c: char| c.is_whitespace() || ",，;；[]".contains(c))
        .filter(|s| !s.is_empty())
        .map(|s| {
            s.parse()
                .map_err(|_| "仅接受整数格坐标，用空格或逗号分隔".into())
        })
        .collect()
}
fn with_scene<T>(f: impl FnOnce(&mut Scene) -> Result<T>) -> Result<T> {
    app(|a| {
        let s = a.scene.as_mut().ok_or("请先载入文件对")?;
        let v = f(s)?;
        a.dirty = true;
        Ok(v)
    })
}

unsafe fn manage_locks(w: HWND) -> Result<()> {
    let items = with_scene(|s| {
        Ok(s.edit
            .locks
            .iter()
            .map(|l| {
                format!(
                    "{} · {}  {:?} → {:?}  ({} 格)",
                    if l.only {
                        "只改这里"
                    } else {
                        "锁定这里"
                    },
                    l.area.name,
                    l.area.bounds.min,
                    l.area.bounds.max,
                    l.area.count()
                )
            })
            .collect::<Vec<_>>())
    })?;
    if items.is_empty() {
        return Err("没有锁区".into());
    }
    let menu = CreatePopupMenu();
    if menu.is_null() {
        return Err("无法打开锁区列表".into());
    }
    AppendMenuW(menu, MF_DISABLED, 0, wide("选择一项查看或解除").as_ptr());
    for (i, name) in items.iter().enumerate() {
        AppendMenuW(
            menu,
            MF_STRING,
            i + 1,
            wide(&name.replace('&', "&&")).as_ptr(),
        );
    }
    let mut point = POINT { x: 18, y: 290 };
    windows_sys::Win32::Graphics::Gdi::ClientToScreen(w, &mut point);
    let cmd = TrackPopupMenu(
        menu,
        TPM_RETURNCMD | TPM_NONOTIFY,
        point.x,
        point.y,
        0,
        w,
        null(),
    );
    DestroyMenu(menu);
    if cmd <= 0 {
        return Ok(());
    }
    let id = cmd as usize - 1;
    let msg = format!("{}\n\n确定解除这一项限制吗？", items[id]);
    if MessageBoxW(
        w,
        wide(&msg).as_ptr(),
        wide("解除锁区").as_ptr(),
        MB_YESNO | MB_DEFBUTTON2 | MB_ICONQUESTION,
    ) == IDYES
    {
        change(|_| Ok(Change::Unlock(id)), |s| s.edit.unlock(id))?;
        app(|a| a.note = "已解除选中的锁区".into());
    }
    Ok(())
}
unsafe fn save(w: HWND) -> Result<bool> {
    if with_scene(|s| Ok(s.edit.pending()))? {
        return Err("请先保留或放弃候选，再另存已提交稿".into());
    }
    let Some(path) = dialog(w, 3, None) else {
        return Ok(false);
    };
    if app(|a| a.session.is_some()) {
        app(|a| {
            a.queue_write(move |ws| {
                ws.export(&path).map_err(|f| f.message)?;
                Ok(format!("已另存 {}", path.display()))
            })
        })?;
        return Ok(true);
    }
    app(|a| a.scene.as_mut().ok_or("尚未载入")?.save_as(&path))?;
    app(|a| {
        a.note = format!(
            "已另存  {}",
            path.file_name().unwrap_or_default().to_string_lossy()
        )
    });
    Ok(true)
}

pub unsafe fn can_leave(w: HWND) -> bool {
    if app(|a| a.writing.is_some()) {
        app(|a| a.note = "正在写入，请完成后再关闭".into());
        return false;
    }
    if app(|a| a.session.is_some()) {
        return true;
    }
    let Some((pending, dirty)) = app(|a| {
        a.scene
            .as_ref()
            .map(|s| (s.edit.pending(), s.edit.unsaved()))
    }) else {
        return true;
    };
    if pending {
        alert(w, "还有待处理的预览，请在“局部编辑”中先保留或放弃。");
        return false;
    }
    if !dirty {
        return true;
    }
    match MessageBoxW(
        w,
        wide(
            "当前工作稿尚未另存。\n\n是：成对另存后继续\n否：放弃当前未保存的修改\n取消：继续编辑",
        )
        .as_ptr(),
        wide("保留当前工作稿？").as_ptr(),
        MB_YESNOCANCEL | MB_ICONQUESTION,
    ) {
        IDYES => save(w).unwrap_or_else(|e| {
            alert(w, &e);
            false
        }),
        IDNO => true,
        _ => false,
    }
}

pub unsafe fn run(w: HWND, t: Tool) {
    if app(|a| {
        a.writing.is_some()
            || a.modal
            || a.scene.is_none() && !matches!(t, Tool::Share | Tool::ImportMod | Tool::RefreshMods)
    }) {
        return;
    }
    app(|a| a.modal = true);
    if let Err(e) = execute(w, t) {
        alert(w, &e);
    }
    app(|a| a.modal = false);
}
fn change(
    remote: impl FnOnce(&crate::sync::Session) -> Result<Change>,
    local: impl FnOnce(&mut Scene) -> Result<()>,
) -> Result<()> {
    app(|a| {
        if let Some(link) = &a.session {
            let op = remote(link)?;
            a.change(op)
        } else {
            local(a.scene.as_mut().ok_or("尚未载入")?)?;
            a.dirty = true;
            Ok(())
        }
    })
}
fn preview((bounds, edits): (editor::Bounds, Vec<editor::Edit>)) -> Result<()> {
    app(|a| {
        if a.session.is_some() {
            a.change(Change::Preview(bounds, edits))
        } else {
            a.scene.as_mut().ok_or("尚未载入")?.preview(bounds, edits)?;
            a.dirty = true;
            Ok(())
        }
    })
}
unsafe fn execute(w: HWND, t: Tool) -> Result<()> {
    use Tool::*;
    if app(|a| {
        a.session
            .as_ref()
            .is_some_and(|l| l.preview_error.is_some())
    }) {
        match t {
            RetryPreview => return app(|a| a.mods.request(Vec::new())),
            Discard => {
                if MessageBoxW(
                    w,
                    wide("此候选无法显示。确认放弃整笔候选并保留现有已提交稿？").as_ptr(),
                    wide("放弃无法载入的候选").as_ptr(),
                    MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2,
                ) != IDYES
                {
                    return Ok(());
                }
            }
            Tab(_) | Share | CopyInvite | Bounds | Room | Clear | ImportMod | RefreshMods => (),
            _ => return Err("当前只读。请补齐候选所需资源并重试，或明确放弃候选".into()),
        }
    }
    let note = match t {
        RetryPreview => return Err("没有需要重试的候选".into()),
        ImportMod => return crate::mods::choose(w),
        RefreshMods => return app(|a| a.mods.request(Vec::new())),
        Share => return collaboration(w),
        CopyInvite => return crate::invite::copy(w),
        Tab(b) => {
            app(|a| a.editing = b);
            return Ok(());
        }
        Save => {
            save(w)?;
            return Ok(());
        }
        Bounds => {
            let b = with_scene(|s| {
                Ok(s.edit.area.as_ref().map(|a| a.bounds).unwrap_or_else(|| {
                    let p = s.pair.info.schematic_offset;
                    editor::Bounds { min: p, max: p }
                }))
            })?;
            let [x, y, z] = b.min;
            let [a, b, c] = b.max;
            let Some(text) = input(
                w,
                "设置三维选区",
                "按 X Y Z 填写起点和终点，包含两端与空气。仅输入一组坐标可选单格。",
                format!("{x} {y} {z}    {a} {b} {c}"),
            ) else {
                return Ok(());
            };
            let v = coords(&text)?;
            let bounds = match *v.as_slice() {
                [x, y, z] => editor::Bounds {
                    min: [x, y, z],
                    max: [x, y, z],
                },
                [x, y, z, a, b, c] => editor::Bounds {
                    min: [x.min(a), y.min(b), z.min(c)],
                    max: [x.max(a), y.max(b), z.max(c)],
                },
                _ => return Err("请填一组或两组 X Y Z 整数坐标".into()),
            };
            let area = Area::from_box(bounds)?;
            with_scene(|s| {
                s.select_area(area);
                Ok(())
            })?;
            "已更新三维选区"
        }
        Room => {
            let (y, name) = with_scene(|s| {
                let j = s.filter.ok_or("请先在“文件与分区”点选一个功能区")?;
                let l = &s.pair.info.levels[s.floor];
                Ok((l.y, l.regions[j].function.clone()))
            })?;
            let Some(v) = input(
                w,
                "确认分区高度",
                &format!(
                    "{} 楼面 Y = {y}。请输入最低 Y 和最高 Y，含两端。只使用实际区域轮廓。",
                    name
                ),
                format!("{y} {y}"),
            ) else {
                return Ok(());
            };
            let numbers = coords(&v)?;
            let &[a, b] = numbers.as_slice() else {
                return Err("请填写最低 Y 和最高 Y".into());
            };
            with_scene(|s| {
                let area = s.region_area(a, b)?;
                s.select_area(area);
                Ok(())
            })?;
            "已按分区轮廓选取"
        }
        Clear => {
            with_scene(|s| {
                s.pick(None, false);
                Ok(())
            })?;
            "已清除选区，锁区保留"
        }
        Protect | Only => {
            let area = with_scene(|s| s.edit.area.clone().ok_or_else(|| "请先选区".into()))?;
            change(
                |_| Ok(Change::Protect(area, t == Only)),
                |s| s.edit.set_lock(t == Only),
            )?;
            if t == Only {
                "选区外已禁止修改"
            } else {
                "选中范围已锁定，含空气"
            }
        }
        Locks => {
            manage_locks(w)?;
            return Ok(());
        }
        Paint | Erase => {
            let (n, old) = with_scene(|s| {
                let a = s.edit.area.as_ref().ok_or("请先设置选区")?;
                Ok((
                    a.count(),
                    s.pair.at(a.bounds.min).unwrap_or(editor::AIR).to_owned(),
                ))
            })?;
            let text = if t == Erase {
                editor::AIR.into()
            } else {
                let Some(v)=input(w,"修改方块",&format!("已选 {n} 格。输入完整方块 ID 和属性，例如 minecraft:oak_log[axis=z]。确定后仅预览。"),if old==editor::AIR{"minecraft:stone".into()}else{old})else{return Ok(())};
                v
            };
            preview(with_scene(|s| s.fill_edits(&text))?)?;
            "请核对候选"
        }
        ImportPatch => {
            let Some(file) = dialog(w, 2, None) else {
                return Ok(());
            };
            preview(with_scene(|s| s.patch_edits(&file))?)?;
            "已载入候选"
        }
        Accept => {
            change(|l| Ok(Change::Commit(l.candidate()?)), Scene::accept)?;
            "已保留修改，原件未改写"
        }
        Discard => {
            change(|l| Ok(Change::Discard(l.candidate()?)), Scene::discard)?;
            "已放弃候选"
        }
        Undo | Redo => {
            change(
                |l| Ok(Change::History(t == Redo, l.target(t == Redo)?)),
                |s| s.history(t == Redo),
            )?;
            if t == Redo {
                "已重做一笔"
            } else {
                "已撤销一笔"
            }
        }
        Confirm => {
            if MessageBoxW(
                w,
                wide("请先逐层检查分区的用途和有效范围。确认当前分区仍适用于修改后的建筑吗？")
                    .as_ptr(),
                wide("确认功能分区").as_ptr(),
                MB_YESNO | MB_DEFBUTTON2 | MB_ICONQUESTION,
            ) != IDYES
            {
                return Ok(());
            }
            change(|_| Ok(Change::Confirm), Scene::confirm_zones)?;
            "已确认分区，另存后生效"
        }
    };
    app(|a| {
        if a.writing.is_none() {
            a.note = note.into()
        }
    });
    Ok(())
}

unsafe fn collaboration(w: HWND) -> Result<()> {
    let (loaded, linked, granted) = app(|a| {
        (
            a.scene.is_some(),
            a.session.is_some(),
            a.session
                .as_ref()
                .is_some_and(|l| l.ws.book.grant.is_some()),
        )
    });
    let menu = CreatePopupMenu();
    if menu.is_null() {
        return Err("无法打开协作菜单".into());
    }
    let editable = app(|a| {
        !a.session
            .as_ref()
            .is_some_and(|l| l.preview_error.is_some())
            && !a.scene.as_ref().is_some_and(|s| s.edit.pending())
    });
    for (id, name, enabled) in [
        (1, "打开共享工作区…", true),
        (7, "新建空白工作区…", true),
        (8, "导入局部几何并预览…", loaded && editable),
        (2, "用当前稿新建工作区…", loaded && editable),
        (3, "查看路径、版本和候选", linked),
        (6, "复制 AI 接入指令", loaded),
        (
            4,
            "授权 AI 在选区内自行提交…",
            linked && !granted && editable,
        ),
        (5, "撤回 AI 提交权限", granted),
    ] {
        AppendMenuW(
            menu,
            if enabled { MF_STRING } else { MF_GRAYED },
            id,
            wide(name).as_ptr(),
        );
    }
    let mut p = POINT { x: 194, y: 54 };
    windows_sys::Win32::Graphics::Gdi::ClientToScreen(w, &mut p);
    let picked = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY, p.x, p.y, 0, w, null());
    DestroyMenu(menu);
    match picked {
        1 => {
            if !can_leave(w) {
                return Ok(());
            }
            if let Some(path) = dialog(w, 4, None) {
                if path.file_name().is_none_or(|n| n != "state.json") {
                    return Err("请选择 state.json".into());
                }
                app(|a| a.connect(path.parent().ok_or("无效目录")?, false))?;
            }
        }
        2 => {
            if with_scene(|s| Ok(s.edit.pending()))? {
                return Err("请先处理现有候选".into());
            }
            if let Some(path) = dialog(w, 5, None) {
                with_scene(|s| {
                    Workspace::create(&path, &s.pair, s.edit.locks.clone(), None, None)
                        .map(|_| ())
                        .map_err(|e| e.message)
                })?;
                app(|a| a.connect(&path, false))?;
            }
        }
        3 => {
            let msg = app(|a| {
                let session = a.session.as_ref().unwrap();
                let l = &session.ws;
                let v = &session.monitor.view;
                format!("{}\n\n工作区 {}\n版本 {}    发布序号 {}\n候选 {}\n最新编辑 {} / {}\n\n{}  ·  {}  ·  {}\n{}\n\n单次接入只记录实际访问。持续在线由客户端应答确认。\n授权和候选在断开后仍保留。",l.dir.display(),l.head.workspace_id,l.head.rev,l.head.seq,l.head.candidate_id.as_deref().unwrap_or("无"),l.head.last_actor,l.head.last_action,v.connection,v.activity,v.last, if l.book.grant.is_some(){"指定区域已授权"}else{"仅预览"})
            });
            MessageBoxW(
                w,
                wide(&msg).as_ptr(),
                wide("共享工作区").as_ptr(),
                MB_OK | MB_ICONINFORMATION,
            );
        }
        4 => {
            let area = with_scene(|s| {
                s.edit
                    .area
                    .clone()
                    .ok_or_else(|| "请先选择要授权的三维区域".into())
            })?;
            let msg=format!("允许此工作区的本地 AI 请求在所选 {} 格内自行保留修改、撤销与重做自己的操作吗？\n范围 {:?} 到 {:?}。保护区仍然生效。权限会随工作区保留，直至主动撤回。",area.count(),area.bounds.min,area.bounds.max);
            if MessageBoxW(
                w,
                wide(&msg).as_ptr(),
                wide("授权 AI 自行提交").as_ptr(),
                MB_YESNO | MB_DEFBUTTON2 | MB_ICONQUESTION,
            ) == IDYES
            {
                app(|a| a.change(Change::Grant(Some(area))))?;
            }
        }
        5 => app(|a| a.change(Change::Grant(None)))?,
        6 => return crate::invite::copy(w),
        7 => {
            if !can_leave(w) {
                return Ok(());
            }
            if let Some(path) = dialog(w, 6, None) {
                Workspace::create_blank(&path, None).map_err(|e| e.message)?;
                app(|a| a.connect(&path, false))?;
            }
        }
        8 => {
            if let Some(path) = dialog(w, 7, None) {
                let (b, source) = crate::workspace::open_piece(&path)?;
                app(|a| -> Result<()> {
                    if a.session.is_some() {
                        a.change(Change::Geometry(b, source))?;
                    } else {
                        let s = a.scene.as_mut().ok_or("请先载入建筑")?;
                        let edits = source.diff(&s.pair, b).map_err(|e| e.message)?;
                        s.preview(b, edits)?;
                        a.dirty = true;
                    }
                    a.editing = true;
                    Ok(())
                })?;
            }
        }
        _ => (),
    }
    Ok(())
}
