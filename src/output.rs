//! 先暂存并备份工作记录，再写入同一稿的文件。回读或核对失败时恢复原状态。
use std::{
    fs, io,
    path::{Path, PathBuf},
};

// Windows 目录联接也能把写入重定向到其他位置。
fn redirected(m: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const REPARSE_POINT: u32 = 0x400;
        m.file_attributes() & REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    {
        m.file_type().is_symlink()
    }
}

pub(super) fn plain_path(path: &Path, directory: bool) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
        Ok(m) if !redirected(&m) && (if directory { m.is_dir() } else { m.is_file() }) => Ok(true),
        Ok(_) => Err(io::Error::other(format!(
            "路径必须为本地普通{}，请检查 {}",
            if directory { "目录" } else { "文件" },
            path.display()
        ))),
    }
}

pub(super) fn matches(path: &Path, expected: &[u8]) -> bool {
    plain_path(path, false).unwrap_or(false)
        && fs::metadata(path).is_ok_and(|m| m.len() == expected.len() as u64)
        && fs::read(path).is_ok_and(|bytes| bytes == expected)
}

// 正式目录只允许三个固定文件。遇到用户已有的内容时保留现场。
pub(super) const NAMES: [&str; 3] = [
    "SVoxel_frame.schem",
    "SVoxel_frame.png",
    "SVoxel_frame.audit.json",
];
pub(super) fn check_dir(out: &Path, delivered: bool) -> io::Result<()> {
    let mut count = 0;
    if plain_path(out, true)? {
        for entry in fs::read_dir(out)? {
            let entry = entry?;
            if !delivered
                || !NAMES.iter().any(|n| entry.file_name() == *n)
                || !plain_path(&entry.path(), false)?
            {
                return Err(io::Error::other(format!(
                    "output 中存在非本次交付的文件或目录，已保留 {}",
                    entry.path().display()
                )));
            }
            count += 1;
        }
    }
    if delivered && count != NAMES.len() {
        return Err(io::Error::other(
            "正式成果缺失，应恰好有投影、预览和复核记录三份文件",
        ));
    }
    Ok(())
}

// Windows 关闭文件到释放目录之间可能有短暂延迟。只等待本次操作，
// 不接管已有的 pending 目录，也不清理其它任务留下的备份。
fn retry(mut operation: impl FnMut() -> io::Result<()>) -> io::Result<()> {
    let mut result = operation();
    if cfg!(windows) {
        for ms in [10, 25, 50, 100] {
            if !matches!(&result,Err(e) if matches!(e.raw_os_error(),Some(5|32|33|145|183))) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(ms));
            result = operation();
        }
    }
    result
}

pub(super) fn publish<const N: usize>(
    work: &Path,
    artifacts: [(PathBuf, Vec<u8>); N],
    check: impl FnOnce(&[(PathBuf, Vec<u8>); N]) -> io::Result<()>,
) -> Result<(), String> {
    let targets: [PathBuf; N] = std::array::from_fn(|i| artifacts[i].0.clone());
    let pending = work.join(".SVoxel_flow.pending");
    // create_dir 也防止另一个正常运行的实例同时覆盖同名结果。
    retry(|| fs::create_dir(&pending)).map_err(|e| {
        format!(
            "不能独占导出目录 {}，请检查其他导出进程或上次中断的备份，{e}",
            pending.display()
        )
    })?;
    let new: [PathBuf; N] = std::array::from_fn(|i| pending.join(format!("new.{i}")));
    let old: [PathBuf; N] = std::array::from_fn(|i| pending.join(format!("old.{i}")));
    let mut moved = [false; N];
    let mut installed = 0;
    let commit = (|| -> Result<(), String> {
        for (i, (_, bytes)) in artifacts.iter().enumerate() {
            fs::write(&new[i], bytes)
                .map_err(|e| format!("暂存 {} 失败，{e}", targets[i].display()))?;
        }
        for (i, path) in targets.iter().enumerate() {
            match fs::symlink_metadata(path) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(format!("无法检查 {}，{e}", path.display())),
                Ok(m)
                    if path.parent() != Some(work)
                        || redirected(&m)
                        || !m.is_file()
                        || m.permissions().readonly() =>
                {
                    return Err(format!("输出位置不是可替换的普通文件，{}", path.display()));
                }
                Ok(_) => {}
            }
            retry(|| fs::rename(path, &old[i]))
                .map_err(|e| format!("无法备份 {}，{e}", path.display()))?;
            moved[i] = true;
        }
        for (i, path) in targets.iter().enumerate() {
            retry(|| fs::rename(&new[i], path))
                .map_err(|e| format!("无法写入 {}，{e}", path.display()))?;
            installed += 1;
        }
        for (path, expected) in &artifacts {
            if !matches(path, expected) {
                return Err(format!("写入后回读不一致，{}", path.display()));
            }
        }
        check(&artifacts).map_err(|e| e.to_string())
    })();
    if let Err(err) = commit {
        let mut restored = true;
        for i in (0..targets.len()).rev() {
            if i < installed && retry(|| fs::remove_file(&targets[i])).is_err() {
                restored = false;
            }
            if moved[i] && retry(|| fs::rename(&old[i], &targets[i])).is_err() {
                restored = false;
            }
            let _ = retry(|| fs::remove_file(&new[i]));
        }
        if !restored {
            return Err(format!(
                "{err}。恢复未完成，请保留并检查 {}",
                pending.display()
            ));
        }
        let _ = retry(|| fs::remove_dir(&pending));
        return Err(format!("{err}。本次导出已撤回"));
    }
    for (i, backup) in old.iter().enumerate() {
        if moved[i] {
            let _ = retry(|| fs::remove_file(backup));
        }
    }
    if let Err(e) = retry(|| fs::remove_dir(&pending)) {
        eprintln!(
            "本组输出均已写入，临时目录 {} 清理失败，{e}",
            pending.display()
        );
    }
    Ok(())
}

/// 仅用于已核对过前后批准记录的最终交付。不同于普通重试，绝不认领陌生 pending。
pub(super) fn resume(work: &Path, out: &Path, artifacts: &[(PathBuf, Vec<u8>)]) -> io::Result<()> {
    let pending = work.join(".SVoxel_flow.pending");
    if !plain_path(out, true)? {
        return Err(io::Error::other("缺少交付目录"));
    }
    for item in fs::read_dir(out)? {
        let item = item?;
        if !artifacts.iter().any(|(p, _)| *p == item.path()) {
            return Err(io::Error::other("输出中有非本次交付文件"));
        }
    }
    let mut missing = Vec::new();
    for (i, (target, data)) in artifacts.iter().enumerate() {
        let staged = pending.join(format!("new.{i}"));
        if plain_path(target, false)? {
            if !matches(target, data) {
                return Err(io::Error::other("已有原件与批准稿冲突"));
            }
        } else if matches(&staged, data) {
            missing.push((staged, target.clone()));
        } else {
            return Err(io::Error::other("中断的暂存文件不完整"));
        }
    }
    missing.push((pending.join("new.3"), work.join("SVoxel_flow.json")));
    for (from, to) in missing {
        if plain_path(&to, false)? {
            return Err(io::Error::other("目标已存在，未覆盖"));
        }
        // 同卷独占安装并保留证据。硬链接不覆盖现有文件，成功后只移除临时文件名。
        fs::hard_link(&from, &to)?;
        let _ = fs::remove_file(&from);
    }
    Ok(())
}
