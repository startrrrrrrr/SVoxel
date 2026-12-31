#![cfg_attr(not(test), windows_subsystem = "windows")]
mod canvas;
mod chunks;
mod commands;
mod editor;
mod invite;
mod mods;
mod render;
mod scene;
mod sync;
#[cfg(test)]
mod tests;
mod ui;
mod watch;
mod workspace;

use canvas::{wide, Canvas};
use scene::Scene;
use std::{
    cell::RefCell,
    ffi::OsString,
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
    ptr::null_mut,
};
use svoxel::pair;
use ui::{Action, App};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{Controls::Dialogs::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

thread_local! {
    // The modal file picker dispatches nested Windows messages. Never hold a mutable borrow across it.
    static APP:RefCell<App>=RefCell::new(App::default());
    static PIXMAP:RefCell<Option<Canvas>>=const{RefCell::new(None)};
}

fn app<T>(f: impl FnOnce(&mut App) -> T) -> T {
    APP.with_borrow_mut(f)
}

unsafe fn dialog(w: HWND, slot: usize, initial: Option<PathBuf>) -> Option<PathBuf> {
    let mut name = vec![0u16; 32768];
    let (filter, title) = match slot {
        0 => ("SVoxel 建筑投影 (*.schem)\0*.schem\0", "导入建筑投影"),
        1 => (
            "SVoxel 功能分区 (*.regions.json)\0*.regions.json\0",
            "导入功能分区",
        ),
        2 => ("修改清单 (*.json)\0*.json\0", "选择要预览的修改清单"),
        4 => (
            "共享工作区 (state.json)\0state.json\0",
            "连接工作区 · 选择 state.json",
        ),
        6 => ("工作区文件夹\0*.*\0", "新建空白工作区 · 输入新文件夹名"),
        7 => ("局部几何 (*.json)\0*.json\0", "导入局部几何 · 仅生成候选"),
        5 => ("工作区文件夹\0*.*\0", "从当前稿建立工作区 · 输入新文件夹名"),
        _ => ("新版本文件夹\0*.*\0", "成对另存 · 输入未使用的新文件夹名"),
    };
    let filter = wide(filter);
    let title = wide(title);
    let creating = matches!(slot, 3 | 5 | 6);
    if creating {
        let default = wide(&format!(
            "SVoxel-{}-{}",
            if matches!(slot, 5 | 6) {
                "协作"
            } else {
                "修订"
            },
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs()
        ));
        name[..default.len()].copy_from_slice(&default);
    }
    let dir = initial.map(|p| wide(&p.to_string_lossy()));
    let mut dlg = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: w,
        lpstrFilter: filter.as_ptr(),
        nFilterIndex: 1,
        lpstrTitle: title.as_ptr(),
        lpstrFile: name.as_mut_ptr(),
        nMaxFile: name.len() as u32,
        lpstrInitialDir: dir.as_ref().map_or(std::ptr::null(), |d| d.as_ptr()),
        Flags: OFN_EXPLORER
            | OFN_PATHMUSTEXIST
            | if creating {
                OFN_NOTESTFILECREATE
            } else {
                OFN_FILEMUSTEXIST
            }
            | OFN_NOCHANGEDIR
            | OFN_DONTADDTORECENT
            | OFN_HIDEREADONLY,
        ..Default::default()
    };
    let ok = if creating {
        GetSaveFileNameW(&mut dlg)
    } else {
        GetOpenFileNameW(&mut dlg)
    };
    if ok != 0 {
        let n = name.iter().position(|&v| v == 0)?;
        return Some(OsString::from_wide(&name[..n]).into());
    }
    let err = CommDlgExtendedError();
    if err != 0 {
        alert(w, &format!("无法打开文件选择窗口，错误 {err}"));
    }
    None
}

unsafe fn alert(w: HWND, s: &str) {
    MessageBoxW(
        w,
        wide(s).as_ptr(),
        wide("SVoxel 3D 工作台").as_ptr(),
        MB_OK | MB_ICONWARNING,
    );
}
unsafe fn repaint(w: HWND, dc: HDC) {
    let mut a = RECT::default();
    GetClientRect(w, &mut a);
    let (width, height) = (a.right, a.bottom);
    if width < 500 || height < 270 {
        return;
    }
    PIXMAP.with_borrow_mut(|buf| {
        if buf.as_ref().is_none_or(|c| c.w != width || c.h != height) {
            *buf = Canvas::new(width, height);
        }
        if let Some(c) = buf {
            app(|s| s.draw(c));
            c.blit(dc);
        }
    });
}

unsafe extern "system" fn events(w: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let (x, y) = (lp as i16 as i32, (lp >> 16) as i16 as i32);
    match msg {
        WM_GETMINMAXINFO => {
            let mm = &mut *(lp as *mut MINMAXINFO);
            mm.ptMinTrackSize = POINT { x: 1000, y: 690 };
        }
        WM_ERASEBKGND => return 1,
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(w, &mut ps);
            repaint(w, dc);
            EndPaint(w, &ps);
            if IsIconic(w) == 0 {
                app(|a| a.frame_presented());
            }
            return 0;
        }
        WM_PRINT | WM_PRINTCLIENT => {
            repaint(w, wp as HDC);
            return 0;
        }
        WM_LBUTTONDOWN | WM_RBUTTONDOWN => {
            let hit = app(|a| a.hit(x, y));
            if let (WM_LBUTTONDOWN, Some(Action::Tool(t))) = (msg, hit) {
                commands::run(w, t);
            } else if msg == WM_LBUTTONDOWN && hit == Some(Action::Load) && !commands::can_leave(w)
            {
                return 0;
            } else if let (WM_LBUTTONDOWN, Some(Action::Choose(slot))) = (msg, hit) {
                let dir = app(|a| {
                    a.import.paths[1 - slot]
                        .as_deref()
                        .and_then(Path::parent)
                        .map(Path::to_owned)
                });
                if let Some(p) = dialog(w, slot, dir) {
                    app(|a| a.import.choose(slot, p));
                }
            } else {
                app(|s| s.down(x, y, msg == WM_RBUTTONDOWN));
                if app(|a| a.drag.is_some()) {
                    SetCapture(w);
                }
            }
        }
        WM_LBUTTONUP | WM_RBUTTONUP => {
            let shift = GetKeyState(VK_SHIFT as i32) < 0;
            app(|s| s.up(x, y, shift));
            if GetCapture() == w {
                ReleaseCapture();
            }
        }
        WM_CAPTURECHANGED => {
            app(|a| a.drag = None);
        }
        WM_MOUSEMOVE => {
            let changed = app(|s| s.motion(x, y));
            if app(|s| s.hover.is_some()) {
                SetCursor(LoadCursorW(null_mut(), IDC_HAND));
            }
            if !changed {
                return 0;
            }
        }
        WM_MOUSEWHEEL => {
            let mut p = POINT { x, y };
            ScreenToClient(w, &mut p);
            app(|s| s.wheel(p.x, p.y, (wp >> 16) as i16 as i32));
        }
        WM_KEYDOWN if GetKeyState(VK_CONTROL as i32) < 0 => {
            use ui::Tool::*;
            let cmd = match wp as u16 {
                VK_Z if GetKeyState(VK_SHIFT as i32) < 0 => Redo,
                VK_Z => Undo,
                VK_Y => Redo,
                VK_S => Save,
                _ => return 0,
            };
            if lp & (1 << 30) == 0 {
                commands::run(w, cmd);
            }
        }
        WM_KEYDOWN => match wp as u16 {
            VK_HOME => app(|s| s.action(Action::Reset)),
            VK_ESCAPE => app(|s| {
                s.import.cancel();
                if let Some(m) = &mut s.scene {
                    m.pick(None, false);
                    s.dirty = true;
                }
            }),
            VK_LEFT | VK_DOWN => app(|s| s.action(Action::Step(-1))),
            VK_RIGHT | VK_UP => app(|s| s.action(Action::Step(1))),
            VK_RETURN
                if app(|s| matches!(s.import.result, Some(Ok(_)))) && commands::can_leave(w) =>
            {
                app(|s| s.action(Action::Load))
            }
            _ => {}
        },
        WM_TIMER => {
            let (resources, message) = app(|s| s.poll_mods());
            if let Some(message) = message {
                mods::result(w, &message);
            }
            let mut failed = None;
            let repaint = app(|s| {
                let imported = s.import.poll();
                let loaded = s.poll_presence() || imported || resources;
                if s.modal || s.drag.is_some() {
                    return loaded;
                }
                let complete = s.completed_write();
                if s.writing.is_some() {
                    return loaded;
                }
                let changed = match s.sync() {
                    Ok(changed) => loaded || changed,
                    Err(e) => {
                        let msg = format!("暂停同步 · {e}");
                        let changed = s.note != msg;
                        s.note = msg;
                        changed || loaded
                    }
                };
                if let Some(result) = complete {
                    match result {
                        Ok(msg) if !msg.is_empty() => s.note = msg,
                        Err(msg) => {
                            s.note = msg.clone();
                            failed = Some(msg);
                        }
                        _ => (),
                    }
                    return true;
                }
                changed
            });
            if let Some(msg) = failed {
                app(|s| s.modal = true);
                alert(w, &msg);
                app(|s| s.modal = false);
            }
            if !repaint {
                return 0;
            }
        }
        WM_SIZE => (),
        WM_CLOSE => {
            if app(|s| s.mods.busy) {
                alert(w, "正在导入或刷新模组。请在处理完成后关闭窗口。");
                return 0;
            }
            if commands::can_leave(w) {
                DestroyWindow(w);
            }
            return 0;
        }
        WM_DESTROY => {
            KillTimer(w, 1);
            PostQuitMessage(0);
            return 0;
        }
        _ => return DefWindowProcW(w, msg, wp, lp),
    }
    InvalidateRect(w, std::ptr::null(), 0);
    0
}

unsafe fn window() -> Result<HWND, String> {
    let instance = GetModuleHandleW(std::ptr::null());
    let class = wide("SVoxelWorkbenchM3");
    let wc = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(events),
        hInstance: instance,
        lpszClassName: class.as_ptr(),
        hCursor: LoadCursorW(null_mut(), IDC_ARROW),
        hIcon: LoadIconW(instance, 101usize as *const u16),
        ..Default::default()
    };
    if RegisterClassW(&wc) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
        return Err("无法初始化工作台窗口".into());
    }
    let mut desktop = RECT::default();
    SystemParametersInfoW(SPI_GETWORKAREA, 0, (&mut desktop as *mut RECT).cast(), 0);
    let width = (desktop.right - desktop.left - 36).clamp(1000, 1380);
    let height = (desktop.bottom - desktop.top - 32).clamp(690, 900);
    let hwnd = CreateWindowExW(
        0,
        class.as_ptr(),
        wide(concat!(
            "SVoxel ",
            env!("CARGO_PKG_VERSION"),
            "   ·   3D 工作台"
        ))
        .as_ptr(),
        WS_OVERLAPPEDWINDOW,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        width,
        height,
        null_mut(),
        null_mut(),
        instance,
        null_mut(),
    );
    if hwnd.is_null() {
        return Err(format!("创建窗口失败，{}", std::io::Error::last_os_error()));
    }
    if SetTimer(hwnd, 1, 70, None) == 0 {
        DestroyWindow(hwnd);
        return Err("无法开启文件核对计时器".into());
    }
    Ok(hwnd)
}

fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if matches!(&args[..], [arg] if arg == "--version" || arg == "-V") {
        println!("SVoxelWB {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    if matches!(&args[..],[arg] if arg=="--protocol") {
        println!("{}", include_str!("../协作协议.md"));
        return;
    }
    if let [ws, dir, mode, id] = &args[..] {
        if ws == "--workspace" && mode == "--session" {
            std::process::exit(workspace::session(Path::new(dir), &id.to_string_lossy()));
        }
        if ws == "--workspace" && mode == "--connect" {
            let result = workspace::connect(Path::new(dir), &id.to_string_lossy());
            println!("{result}");
            std::process::exit(if result["ok"] == true { 0 } else { 2 });
        }
    }
    if args.iter().any(|arg| arg == "--request") {
        let result = match &args[..] {
            [a, b, c, d] if a == "--workspace" && c == "--request" => {
                workspace::run(Path::new(b), Path::new(d))
            }
            [a, b, c, d] if a == "--request" && c == "--workspace" => {
                workspace::run(Path::new(d), Path::new(b))
            }
            _ => {
                serde_json::json!({"ok":false,"code":"ARGS","error":"SVoxelWB.exe --workspace <目录> --request <JSON 文件>"})
            }
        };
        println!("{result}");
        std::process::exit(if result["ok"] == true { 0 } else { 2 })
    }
    if args.first().is_some_and(|a| a == "--check-pair") {
        use serde_json::json;
        let res = match &args[..] {
            [_, a, b] => pair::read(Path::new(a), Path::new(b)),
            _ => Err("需要同时提供 .schem 和 .regions.json".into()),
        };
        let (info, code) = match res {
            Ok(p) => (
                json!({"ok":true,"pair_id":p.info.pair_id,"size":p.info.size,"offset":p.info.schematic_offset,
                "non_air":p.non_air,"status":p.info.status,"regions_digest":p.enhanced,"levels":p.info.levels.len()}),
                0,
            ),
            Err(e) => (json!({"ok":false,"error":e}), 2),
        };
        println!("{info}");
        std::process::exit(code);
    }
    let loaded = match &args[..] {
        [] => Ok(None),
        [file]
            if Path::new(file)
                .file_name()
                .is_some_and(|n| n == "state.json") =>
        {
            let dir = Path::new(file).parent().unwrap_or_else(|| Path::new("."));
            app(|a| a.connect(dir, false)).map(|_| None)
        }
        [op, dir, rest @ ..]
            if op == "--workspace"
                && (rest.is_empty() || rest.len() == 1 && rest[0] == "--trace") =>
        {
            app(|a| a.connect(Path::new(dir), !rest.is_empty())).map(|_| None)
        }
        [op, a, b] if op == "--open" => {
            pair::read_for_edit(Path::new(a), Path::new(b)).map(|p| Some(Scene::new(p)))
        }
        _ => Err("请选择成对文件。命令行用 --open building.schem building.regions.json".into()),
    };
    unsafe {
        match loaded {
            Ok(Some(scene)) => app(|a| a.scene = Some(scene)),
            Ok(None) => (),
            Err(e) => {
                alert(null_mut(), &e);
                return;
            }
        }
        match window() {
            Ok(w) => {
                app(|a| a.hwnd = w as usize);
                ShowWindow(w, SW_SHOW);
                UpdateWindow(w);
                let mut msg = MSG::default();
                while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            Err(e) => alert(null_mut(), &e),
        }
    }
}
