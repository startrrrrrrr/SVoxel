//! 每个预写文件都有独占凭据，锁外准备也受保护。旧文件和未知来源一律不动。
use super::{key, Workspace};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

pub(super) struct Lease {
    file: File,
    path: PathBuf,
}

pub(super) fn regular(path: &Path, dir: bool) -> bool {
    use std::os::windows::fs::MetadataExt;
    fs::symlink_metadata(path).is_ok_and(|m| {
        m.file_attributes() & 0x400 == 0 && if dir { m.is_dir() } else { m.is_file() }
    })
}

pub(super) fn remove_pair(path: &Path) -> io::Result<()> {
    for name in ["building.schem", "building.regions.json"] {
        match fs::remove_file(path.join(name)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            r => r?,
        }
    }
    fs::remove_dir(path)
}

impl Lease {
    pub(super) fn reserve(dir: &Path) -> io::Result<(Self, PathBuf)> {
        let folder = dir
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or(io::ErrorKind::InvalidInput)?;
        Self::acquire(
            dir.parent().ok_or(io::ErrorKind::InvalidInput)?,
            folder,
            dir,
        )
    }
    // 访问记录和心跳不使用工作区写锁，也独立登记暂存，强停后不会残留随机 tmp。
    pub(super) fn auxiliary(root: &Path) -> io::Result<(Self, PathBuf)> {
        Self::acquire(root, "aux", root)
    }
    fn acquire(root: &Path, folder: &str, dir: &Path) -> io::Result<(Self, PathBuf)> {
        let id = key();
        let path = root.join(format!(".svx-{folder}-{id}.lease"));
        let mut file = OpenOptions::new()
            .create_new(true)
            .read(true)
            .write(true)
            .open(&path)?;
        file.try_lock().map_err(io::Error::other)?;
        file.write_all(id.as_bytes())?;
        Ok((Self { file, path }, dir.join(format!(".{id}.staging"))))
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
        let _ = self.file.unlock();
    }
}

impl Workspace {
    pub fn reap_staging(&self) {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return;
        };
        for entry in entries.flatten() {
            let file = entry.path();
            let Some(name) = file
                .file_name()
                .and_then(|s| s.to_str())
                .and_then(|s| s.strip_prefix(".svx-"))
                .and_then(|s| s.strip_suffix(".lease"))
            else {
                continue;
            };
            let Some((part, id)) = name.split_once('-') else {
                continue;
            };
            if !matches!(part, "batches" | "revisions" | "aux")
                || id.len() > 96
                || id.split('-').count() != 3
                || !id
                    .split('-')
                    .all(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_hexdigit()))
                || !regular(&file, false)
            {
                continue;
            }
            let folder = if part == "aux" {
                self.dir.clone()
            } else {
                self.dir.join(part)
            };
            if !regular(&folder, true) {
                continue;
            }
            let p = folder.join(format!(".{id}.staging"));
            let Ok(mut f) = OpenOptions::new().read(true).write(true).open(&file) else {
                continue;
            };
            // 进程异常退出时 Windows 会释放锁。新建凭据还没有写入完整编号时也不能清理。
            if !f.metadata().is_ok_and(|m| m.len() == id.len() as u64) || f.try_lock().is_err() {
                continue;
            }
            let mut marker = String::new();
            if (&mut f).take(100).read_to_string(&mut marker).is_err() || marker != id {
                continue;
            }
            if part != "revisions" && regular(&p, false) {
                let _ = fs::remove_file(&p);
            }
            if part == "revisions" && regular(&p, true) {
                let Ok(files) = fs::read_dir(&p) else {
                    continue;
                };
                if !files.into_iter().all(|v| {
                    v.is_ok_and(|e| {
                        matches!(
                            e.file_name().to_str(),
                            Some("building.schem" | "building.regions.json")
                        ) && regular(&e.path(), false)
                    })
                }) {
                    continue;
                }
                let _ = remove_pair(&p);
            }
            if matches!(fs::symlink_metadata(&p),Err(e) if e.kind()==io::ErrorKind::NotFound) {
                let _ = fs::remove_file(&file);
            }
        }
    }
}

/// 只持有本次成功创建的私有暂存目录。突然退出留下的其他目录绝不当成新工作区。
pub(super) struct Initial(PathBuf);
impl Initial {
    pub(super) fn new(parent: &Path) -> io::Result<Self> {
        let path = parent.join(format!(".svx-init-{}.pending", key()));
        fs::create_dir(&path)?;
        Ok(Self(path))
    }
    pub(super) fn path(&self) -> &Path {
        &self.0
    }
    pub(super) fn publish(mut self, dest: &Path) -> super::Result<()> {
        let existed = dest.try_exists()?;
        if existed {
            // Windows 不允许目录覆盖改名。remove_dir 只会成功移除仍为空的普通目录。
            if !regular(dest, true) || fs::remove_dir(dest).is_err() {
                return Err(super::err("EXISTS", "目标目录已被占用，未写入工作区"));
            }
        }
        if let Err(e) = fs::rename(&self.0, dest) {
            if existed {
                let _ = fs::create_dir(dest);
            }
            return Err(e.into());
        }
        self.0.clear();
        Ok(())
    }
}
impl Drop for Initial {
    fn drop(&mut self) {
        // 不递归清理用户选择的目标，也不跟随目录联接。
        if !self.0.as_os_str().is_empty() && regular(&self.0, true) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}
