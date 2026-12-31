//! 工作台共享的 Windows 目录变化信号。一个实例始终使用一种监听范围。
use std::{
    fs::File,
    io,
    os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle},
    path::Path,
};
use windows_sys::Win32::{
    Foundation::{HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT},
    Storage::FileSystem::{
        FindCloseChangeNotification, FindFirstChangeNotificationW, FindNextChangeNotification,
        GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
    },
    System::Threading::WaitForSingleObject,
};

// 各进程独立监听。即便复制工具还原了时间戳，内容写入也能触发重新核对。
// 只在后台轮询或处理业务请求时消费通知，心跳不做文件 I/O。
#[derive(Default)]
pub(crate) struct DirectoryWatch {
    notification: Option<HANDLE>,
    directory: Option<[u32; 3]>,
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

impl DirectoryWatch {
    pub(crate) fn reset(&mut self) {
        self.directory = None;
        if let Some(h) = self.notification.take() {
            unsafe {
                FindCloseChangeNotification(h);
            }
        }
    }
    pub(crate) fn changed(&mut self, root: &Path, filter: u32) -> bool {
        let identity = match directory_id(root) {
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
        let h = unsafe { FindFirstChangeNotificationW(name.as_ptr(), 0, filter) };
        if h != INVALID_HANDLE_VALUE {
            self.directory = Some(identity);
            self.notification = Some(h);
        }
        true
    }
}
impl Drop for DirectoryWatch {
    fn drop(&mut self) {
        self.reset()
    }
}
