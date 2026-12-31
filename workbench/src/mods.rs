//! WB 只导入 JAR 资源，不启动 Java。目录枚举、复制、索引都在同一后台线程。
use crate::{app, ui::App, wide};
use std::{
    ffi::OsString,
    fs::{self, File},
    io::{self, Read},
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError},
    time::{Duration, Instant},
};
use svoxel::blocks::{self, ModBatch};
use windows_sys::Win32::{
    Foundation::{HANDLE, HWND, INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT},
    Storage::FileSystem::{
        FindCloseChangeNotification, FindFirstChangeNotificationW, FindNextChangeNotification,
        GetFileInformationByHandle, MoveFileW, BY_HANDLE_FILE_INFORMATION,
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_NOTIFY_CHANGE_CREATION,
        FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE,
        FILE_READ_ATTRIBUTES,
    },
    System::Threading::WaitForSingleObject,
    UI::{Controls::Dialogs::*, WindowsAndMessaging::*},
};
type Result<T> = std::result::Result<T, String>;

// 各进程独立监听。即便复制工具还原了时间戳，内容写入也能触发重新核对。
// 只在后台轮询或处理业务请求时消费通知，心跳不做文件 I/O。
#[derive(Default)]
pub(crate) struct Watch {
    notification: Option<HANDLE>,
    directory: Option<[u32; 3]>,
    pub(crate) generation: Vec<u8>,
}

// 目录被移走时，原监听仍会跟随旧目录。按卷号、文件编号核对当前路径。
fn directory_id(path: &Path) -> io::Result<[u32; 3]> {
    let f = File::options()
        .access_mode(FILE_READ_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    if unsafe { GetFileInformationByHandle(f.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok([
        info.dwVolumeSerialNumber,
        info.nFileIndexHigh,
        info.nFileIndexLow,
    ])
}

impl Watch {
    fn reset(&mut self) {
        self.directory = None;
        if let Some(h) = self.notification.take() {
            unsafe {
                FindCloseChangeNotification(h);
            }
        }
    }
    pub(crate) fn changed(&mut self) -> bool {
        let Ok(root) = blocks::mods_dir() else {
            self.reset();
            return true;
        };
        let identity = match directory_id(&root) {
            Ok(id) => id,
            Err(error) => {
                let changed =
                    self.notification.is_some() || error.kind() != io::ErrorKind::NotFound;
                self.reset();
                return changed;
            }
        };
        if self.directory != Some(identity) {
            self.reset();
        }
        if let Some(h) = self.notification {
            match unsafe { WaitForSingleObject(h, 0) } {
                WAIT_TIMEOUT => return false,
                WAIT_OBJECT_0 if unsafe { FindNextChangeNotification(h) } != 0 => return true,
                _ => self.reset(),
            }
        }
        let name: Vec<_> = root.as_os_str().encode_wide().chain(Some(0)).collect();
        let h = unsafe {
            FindFirstChangeNotificationW(
                name.as_ptr(),
                0,
                FILE_NOTIFY_CHANGE_FILE_NAME
                    | FILE_NOTIFY_CHANGE_SIZE
                    | FILE_NOTIFY_CHANGE_LAST_WRITE
                    | FILE_NOTIFY_CHANGE_CREATION,
            )
        };
        if h != INVALID_HANDLE_VALUE {
            self.directory = Some(identity);
            self.notification = Some(h);
        }
        true
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        self.reset()
    }
}

fn paths(buf: &[u16]) -> Vec<PathBuf> {
    // Windows 单选返回完整路径，多选则是一个目录和多个零分隔的文件名。
    let mut parts = buf
        .split(|c| *c == 0)
        .take_while(|v| !v.is_empty())
        .map(OsString::from_wide);
    let Some(first) = parts.next() else {
        return Vec::new();
    };
    let first = PathBuf::from(first);
    let mut files: Vec<_> = parts.map(|child| first.join(child)).collect();
    if files.is_empty() {
        files.push(first);
    }
    files
}

pub unsafe fn choose(hwnd: HWND) -> Result<()> {
    let mut names = vec![0u16; 65536];
    let filter = wide("Minecraft 模组资源 (*.jar)\0*.jar\0");
    let title = wide("导入 MOD · 选择一个或多个 JAR");
    let mut dialog = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd,
        lpstrFilter: filter.as_ptr(),
        nFilterIndex: 1,
        lpstrTitle: title.as_ptr(),
        lpstrFile: names.as_mut_ptr(),
        nMaxFile: names.len() as u32,
        Flags: OFN_EXPLORER
            | OFN_PATHMUSTEXIST
            | OFN_FILEMUSTEXIST
            | OFN_ALLOWMULTISELECT
            | OFN_NOCHANGEDIR
            | OFN_DONTADDTORECENT
            | OFN_HIDEREADONLY,
        ..Default::default()
    };
    if GetOpenFileNameW(&mut dialog) == 0 {
        return match CommDlgExtendedError() {
            0 => Ok(()),
            e => Err(format!("打开选择窗口失败（{e}）。若选择过多，请分批导入。")),
        };
    }
    let selected = paths(&names);
    if selected.is_empty() || selected.len() > 1024 {
        return Err("一次可选择 1 至 1024 个 JAR".into());
    }
    app(|a| a.mods.request(selected))
}

fn import(root: &Path, from: &Path, batch: &mut ModBatch) -> Result<String> {
    if !from
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("jar"))
    {
        return Err("请选择 .jar 文件".into());
    }
    let meta = fs::symlink_metadata(from).map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.file_attributes() & 0x400 != 0 || meta.len() > 1 << 30 {
        return Err("仅支持不超过 1 GiB 的本地普通 JAR 文件".into());
    }
    let dst = root.join(from.file_name().ok_or("缺少文件名")?);
    if dst.try_exists().map_err(|e| e.to_string())? {
        if fs::canonicalize(from).map_err(|e| e.to_string())?
            == fs::canonicalize(&dst).map_err(|e| e.to_string())?
        {
            return Ok("已在 mods 中，本次重新扫描".into());
        }
        return Err("同名文件已存在，未覆盖。请核对后手动替换并刷新".into());
    }
    // 复制时扩展名不是 .jar，其他工作台不会看到未复制完的包。目标已存在则绝不替换。
    let tmp = root.join(format!(
        ".svx-{}-{}.tmp",
        std::process::id(),
        crate::workspace::now()
    ));
    let mut out = File::create_new(&tmp).map_err(|e| e.to_string())?;
    let run = || -> Result<String> {
        let mut input = File::open(from)
            .map_err(|e| e.to_string())?
            .take(meta.len() + 1);
        let bytes = io::copy(&mut input, &mut out).map_err(|e| e.to_string())?;
        if meta.len() != bytes {
            return Err("源文件大小已改变，请等待复制完成".into());
        }
        out.sync_all().map_err(|e| e.to_string())?;
        drop(out);
        let count = batch.install(&tmp, || {
            let native = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
            // MoveFileW 在同一目录原子改名；不会覆盖同时出现的同名文件。
            if unsafe { MoveFileW(native(&tmp).as_ptr(), native(&dst).as_ptr()) } == 0 {
                return Err(io::Error::last_os_error().to_string());
            }
            Ok(())
        })?;
        Ok(format!("已导入，{count} 个方块候选"))
    };
    let result = run();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

struct Update {
    requested: bool,
    report: Result<blocks::ModReport>,
    details: Vec<String>,
}

fn update(files: Option<Vec<PathBuf>>, force: bool) -> Option<Update> {
    let requested = files.is_some();
    let mut details = Vec::new();
    let result = (|| -> Result<_> {
        if let Some(paths) = files.filter(|p| !p.is_empty()) {
            let root = blocks::mods_dir()?;
            fs::create_dir_all(&root).map_err(|e| format!("无法创建 mods 目录，{e}"))?;
            let mut batch = ModBatch::begin()?;
            for path in paths {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let msg =
                    import(&root, &path, &mut batch).unwrap_or_else(|e| format!("未导入，{e}"));
                details.push(format!("{name}　{msg}"));
            }
        }
        if requested {
            blocks::refresh_mods(true)
        } else {
            blocks::sync_mods(force)
        }
    })();
    let report = match result {
        Ok(None) => return None,
        Ok(Some(report)) => Ok(report),
        Err(e) => Err(e),
    };
    Some(Update {
        requested,
        report,
        details,
    })
}

#[derive(Default)]
pub struct Loader {
    worker: Option<(Sender<Vec<PathBuf>>, Receiver<Update>)>,
    pub busy: bool,
    pub jars: usize,
    pub warning: bool,
    pub message: Option<(String, Instant)>,
}

impl Loader {
    fn start(&mut self) -> Result<()> {
        if self.worker.is_some() {
            return Ok(());
        }
        let (send, jobs) = mpsc::channel();
        let (done, receive) = mpsc::channel();
        std::thread::Builder::new()
            .name("svx-mods".into())
            .spawn(move || {
                let mut first = true;
                let mut last_error = None;
                let mut retry = false;
                let mut watch = Watch::default();
                loop {
                    let files = if first {
                        None
                    } else {
                        match jobs.recv_timeout(Duration::from_secs(1)) {
                            Err(RecvTimeoutError::Disconnected) => break,
                            Err(RecvTimeoutError::Timeout) => None,
                            Ok(files) => Some(files),
                        }
                    };
                    // 外部复制可能尚未结束。警告时延迟重试一次，避免损坏包导致反复解压。
                    let recheck = std::mem::take(&mut retry);
                    let changed = watch.changed();
                    if let Some(result) =
                        update(files, changed || first || recheck || last_error.is_some())
                    {
                        retry = !recheck
                            && result.report.as_ref().is_ok_and(|r| !r.warnings.is_empty());
                        let error = result.report.as_ref().err().cloned();
                        if (result.requested || error.is_none() || error != last_error)
                            && done.send(result).is_err()
                        {
                            break;
                        }
                        last_error = error;
                    }
                    first = false;
                }
            })
            .map_err(|e| e.to_string())?;
        self.worker = Some((send, receive));
        Ok(())
    }

    pub fn request(&mut self, files: Vec<PathBuf>) -> Result<()> {
        if self.busy {
            return Err("正在读取模组，请稍候".into());
        }
        self.start()?;
        self.worker
            .as_ref()
            .unwrap()
            .0
            .send(files)
            .map_err(|_| "请重试导入")?;
        self.busy = true;
        Ok(())
    }

    fn next(&mut self) -> Option<Update> {
        if let Err(e) = self.start() {
            return Some(Update {
                requested: false,
                report: Err(e),
                details: vec![],
            });
        }
        match self.worker.as_ref()?.1.try_recv() {
            Ok(u) => Some(u),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                self.worker = None;
                Some(Update {
                    requested: self.busy,
                    report: Err("读取模组时发生异常，请重试".into()),
                    details: vec![],
                })
            }
        }
    }
}

impl App {
    pub fn poll_mods(&mut self) -> (bool, Option<String>) {
        let expired = self
            .mods
            .message
            .as_ref()
            .is_some_and(|(_, t)| Instant::now() >= *t);
        if expired {
            self.mods.message = None
        }
        if self.modal || self.writing.is_some() {
            return (expired, None);
        }
        let Some(mut update) = self.mods.next() else {
            return (expired, None);
        };
        if update.requested {
            self.mods.busy = false
        }
        let summary = match update.report {
            Ok(report) => {
                self.mods.jars = report.jars;
                self.mods.warning = !report.warnings.is_empty();
                if update.requested {
                    if let Some(link) = &self.session {
                        if let Err(e) = link.ws.signal_mod_refresh() {
                            self.mods.warning = true;
                            update.details.insert(
                                0,
                                format!("工作台已刷新，未能通知持续会话，{}", e.message),
                            );
                        }
                    }
                }
                update.details.extend(report.warnings);
                if let Some(Ok(pair)) = &mut self.import.result {
                    pair.refresh_mod_colors();
                }
                if let Some(scene) = &mut self.scene {
                    self.dirty |= scene.pair.refresh_mod_colors();
                }
                if self
                    .session
                    .as_ref()
                    .is_some_and(|l| l.preview_error.is_some())
                {
                    if let Err(e) = self.retry_candidate() {
                        update.details.push(format!("候选仍需处理，{e}"));
                    }
                }
                format!(
                    "已读取 {} 个模组 · {} 个方块候选",
                    report.jars, report.candidates
                )
            }
            Err(e) => {
                self.mods.warning = true;
                format!("读取失败，{e}")
            }
        };
        let details = if update.requested {
            let mut body = summary.clone();
            for line in update.details.iter().take(10) {
                body.push('\n');
                body.extend(line.chars().take(145));
            }
            if update.details.len() > 10 {
                body.push_str("\n其余记录已省略。");
            }
            body.push_str("\n\n仅读取 JAR 静态资源。游戏端仍需安装相应模组。");
            Some(body)
        } else {
            None
        };
        if update.requested || self.mods.jars != 0 || self.mods.warning {
            self.mods.message = Some((summary, Instant::now() + Duration::from_secs(4)));
        }
        (true, details)
    }
}

pub unsafe fn result(w: HWND, text: &str) {
    app(|a| a.modal = true);
    MessageBoxW(
        w,
        wide(text).as_ptr(),
        wide("SVoxel · 模组资源").as_ptr(),
        MB_OK | MB_ICONINFORMATION,
    );
    app(|a| a.modal = false);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_picker_keeps_complete_names() {
        let decode = |s: &str| paths(&s.encode_utf16().collect::<Vec<_>>());
        assert!(decode("\0\0").is_empty());
        assert_eq!(
            decode("D:\\中文 名\\单个.jar\0\0"),
            [PathBuf::from(r"D:\中文 名\单个.jar")]
        );
        assert_eq!(
            decode("D:\\模组\0甲.jar\0乙 2.JAR\0\0"),
            [
                PathBuf::from(r"D:\模组\甲.jar"),
                PathBuf::from(r"D:\模组\乙 2.JAR"),
            ]
        );
    }
}
