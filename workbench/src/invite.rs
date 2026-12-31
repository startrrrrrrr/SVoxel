//! 所有动态路径只作为 PowerShell 字面值传给工作台，复制动作不运行命令或授权。
use super::{
    app, wide,
    workspace::{self, Workspace},
};
use std::{
    path::Path,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{GlobalFree, HWND},
    System::{DataExchange::*, Memory::*},
    UI::WindowsAndMessaging::*,
};

fn quote(s: &str) -> String {
    // PowerShell 同样识别弯引号。单双引号、空格和 $ 不能使路径产生额外命令。
    let mut q = String::from("'");
    for c in s.chars() {
        if matches!(c, '\'' | '\u{2018}' | '\u{2019}' | '\u{201a}' | '\u{201b}') {
            q.push(c);
        }
        q.push(c);
    }
    q.push('\'');
    q
}

fn instructions(exe: &Path, dir: &Path, id: &str) -> Result<String, String> {
    let text = |p: &Path| {
        p.to_str()
            .map(quote)
            .ok_or("路径无法转成 Unicode，请更换目录")
    };
    let app = text(exe)?;
    let path = text(dir)?;
    let folder = exe.parent().ok_or("无法确定安装目录")?;
    let protocol = [
        folder.join("workbench").join("协作协议.md"),
        folder.join("协作协议.md"),
    ]
    .into_iter()
    .find(|p| p.is_file())
    .map(|p| text(&p))
    .transpose()?;
    let guide = protocol.map_or_else(
        || "本机未附文档，请使用内嵌协议。".into(),
        |p| format!("协议文件 {p}。"),
    );
    let id = quote(id);
    Ok(format!("请接入我当前的 SVoxel 3D 工作台。先只读核对，不要改动建筑。\r\n\
{guide}请读取当前 EXE 内嵌的协作协议，再在本机 PowerShell 运行接入核对。\r\n\
& {app} --protocol | Out-String\r\n\
& {app} --workspace {path} --connect {id} | Out-String\r\n\
核对返回的 ok、workspace_id、rev、seq、access、grant、locks 和 candidate_id。向我报告实际权限、版本和待复核格数。若无法执行或编号不符请停止并说明，不要声称已连接。\r\n\
单次核对只表示一次访问。仅在客户端确实支持协议中的持续会话时使用 --session，心跳由客户端程序自动处理。不要让模型循环发请求。\r\n\
后续收到修改要求后才用同一 EXE、同一 --workspace 和 --request 调用。先 read 或 measure，按最新版本和锁区提交 preview，等我复核。不得直接改工作区文件。"))
}

// 仅在成功转交所有权后保留 HGLOBAL。打开其他窗口的剪贴板失败时不清空原内容。
unsafe fn clipboard(hwnd: HWND, s: &str) -> Result<(), String> {
    let utf = wide(s);
    let buf = GlobalAlloc(GMEM_MOVEABLE, std::mem::size_of_val(utf.as_slice()));
    if buf.is_null() {
        return Err("剪贴板内存不足".into());
    }
    let ptr = GlobalLock(buf).cast::<u16>();
    if ptr.is_null() {
        GlobalFree(buf);
        return Err("无法写入剪贴板缓冲区".into());
    }
    std::ptr::copy_nonoverlapping(utf.as_ptr(), ptr, utf.len());
    GlobalUnlock(buf);
    if OpenClipboard(hwnd) == 0 {
        GlobalFree(buf);
        return Err("剪贴板忙，请稍后再次复制。当前工作区已保留。".into());
    }
    const CF_UNICODETEXT: u32 = 13;
    let ok = EmptyClipboard() != 0 && !SetClipboardData(CF_UNICODETEXT, buf).is_null();
    CloseClipboard();
    if !ok {
        GlobalFree(buf);
        return Err("复制失败，请再次点击复制 AI 接入指令".into());
    }
    Ok(())
}

pub unsafe fn copy(hwnd: HWND) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    if app(|a| a.session.is_none()) {
        let changed = app(|a| {
            let scene = a.scene.as_ref().ok_or("请先载入建筑")?;
            if scene.edit.pending() {
                return Err("请先处理单机候选再建立共享工作区");
            }
            Ok(scene.edit.unsaved() || scene.edit.depths() != (0, 0))
        })?;
        if changed
            && MessageBoxW(
                hwnd,
                wide("将当前稿和锁区复制到新工作区。单机撤销与重做历史不会迁移。继续吗？").as_ptr(),
                wide("切换到共享工作区").as_ptr(),
                MB_YESNO | MB_DEFBUTTON2 | MB_ICONQUESTION,
            ) != IDYES
        {
            return Ok(());
        }
        let parent = exe.with_file_name("协作工作区");
        std::fs::create_dir_all(&parent)
            .map_err(|e| format!("无法创建协作目录，{e}。请从协作菜单手动选择可写目录。"))?;
        let path = parent.join(format!("建筑-{:x}", workspace::now()));
        app(|a| {
            let s = a.scene.as_ref().ok_or("请先载入建筑")?;
            Workspace::create(&path, &s.pair, s.edit.locks.clone(), None, None)
                .map_err(|e| e.message)?;
            a.connect(&path, false)
        })?;
    }
    let (dir, id) = app(|a| {
        a.session
            .as_ref()
            .map(|s| (s.ws.dir.clone(), s.ws.head.workspace_id.clone()))
    })
    .ok_or("工作区未连接")?;
    let dir = std::path::absolute(dir).map_err(|e| e.to_string())?;
    if Workspace::peek(&dir).map_err(|e| e.message)?.workspace_id != id {
        return Err("工作区已更换，请重新打开后再复制".into());
    }
    let invite = instructions(&exe, &dir, &id)?;
    clipboard(hwnd, &invite)?;
    app(|a| {
        if let Some(s) = &mut a.session {
            s.copied_until = Some(Instant::now() + Duration::from_secs(3));
        }
        a.note = "接入指令已复制，请粘贴给能执行本地命令的 AI".into();
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paths_are_quoted_and_protocol_does_not_require_a_side_file() {
        let p = instructions(
            Path::new(r"C:\AI 工具\SVoxelWB.exe"),
            Path::new(r"D:\O'Brien\$名字 & 设计"),
            "demo-321",
        )
        .unwrap();
        assert!(p.contains(r"--workspace 'D:\O''Brien\$名字 & 设计' --connect 'demo-321'"));
        assert!(p.contains("--protocol"));
        assert!(!p.contains("commit"));
    }
}
