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
pub(super) fn artifacts(out: &Path, items: [Vec<u8>; 3]) -> [(PathBuf, Vec<u8>); 3] {
    let mut names = NAMES.into_iter();
    items.map(|bytes| (out.join(names.next().unwrap()), bytes))
}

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
pub(crate) fn retry(mut operation: impl FnMut() -> io::Result<()>) -> io::Result<()> {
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

const PENDING: &str = ".SVoxel_flow.pending";
const JOURNAL: &str = "transaction.json";

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Journal {
    root: PathBuf,
    session: String,
    revision: Option<String>,
    files: Vec<Entry>,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    name: String,
    prior: Option<String>,
    next: String,
}

fn digest(path: &Path) -> io::Result<Option<String>> {
    if plain_path(path, false)? {
        file_hash(path).map(Some)
    } else {
        Ok(None)
    }
}

pub(super) fn file_hash(path: &Path) -> io::Result<String> {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    io::copy(&mut fs::File::open(path)?, &mut hash)?;
    Ok(format!("{:x}", hash.finalize()))
}

#[derive(serde::Deserialize)]
struct Identity {
    session: String,
    draft: Option<Revision>,
}
#[derive(serde::Deserialize)]
struct Revision {
    revision: String,
}

fn identity(data: &[u8]) -> io::Result<(String, Option<String>)> {
    let id: Identity = serde_json::from_slice(data)?;
    Ok((id.session, id.draft.map(|d| d.revision)))
}

// 所有路径都由程序构造。日志只记录目标名和指纹，绝不将日志内的路径用于写入。
fn targets(work: &Path, files: &[Entry]) -> io::Result<(usize, Vec<PathBuf>)> {
    use crate::workflow::{GEOMETRY, LEVELS, PREVIEW, STATE, WIRE, WIRE_GEOMETRY};
    let names = files.iter().map(|e| e.name.as_str()).collect::<Vec<_>>();
    if names == [NAMES[0], NAMES[1], NAMES[2], STATE] {
        let out = work.parent().unwrap().join("output");
        if !plain_path(&out, true)? {
            return Err(io::Error::other("缺少交付目录"));
        }
        return Ok((
            3,
            NAMES
                .map(|name| out.join(name))
                .into_iter()
                .chain([work.join(STATE)])
                .collect(),
        ));
    }
    if !matches!(
        names.as_slice(),
        [STATE]
            | [STATE, PREVIEW, GEOMETRY]
            | [STATE, PREVIEW, GEOMETRY, LEVELS]
            | [STATE, PREVIEW, GEOMETRY, WIRE, WIRE_GEOMETRY]
            | [STATE, PREVIEW, GEOMETRY, LEVELS, WIRE, WIRE_GEOMETRY]
    ) {
        return Err(io::Error::other("未知的任务文件组"));
    }
    Ok((0, names.iter().map(|name| work.join(name)).collect()))
}

fn record(work: &Path, items: &[(PathBuf, Vec<u8>)]) -> io::Result<Vec<u8>> {
    let mut files = Vec::with_capacity(items.len());
    for (path, data) in items {
        files.push(Entry {
            name: path.file_name().unwrap().to_string_lossy().into_owned(),
            prior: digest(path)?,
            next: crate::sha256(data),
        });
    }
    let (i, paths) = targets(work, &files)?;
    if paths.iter().ne(items.iter().map(|x| &x.0)) {
        return Err(io::Error::other("任务文件路径不一致"));
    }
    let (session, revision) = identity(&items[i].1)?;
    Ok(serde_json::to_vec(&Journal {
        root: fs::canonicalize(work)?,
        session,
        revision,
        files,
    })?)
}

// 持有任务锁后先完整核对，再补缺，不覆盖现存文件。旧式最终交付仍由 --verify 复算。
pub(super) fn recover(work: &Path) -> io::Result<()> {
    let dir = work.join(PENDING);
    let journal = dir.join(JOURNAL);
    if !plain_path(&dir, true)? || !plain_path(&journal, false)? {
        return Ok(());
    }
    let invalid = || io::Error::other("中断事务的目录、稿件或内容不一致，保留现场");
    if fs::metadata(&journal)?.len() > 16384 {
        return Err(invalid());
    }
    let log: Journal = serde_json::from_slice(&fs::read(&journal)?)?;
    if fs::canonicalize(work)? != log.root {
        return Err(invalid());
    }
    let (state, paths) = targets(work, &log.files)?;
    let old = |i: usize| dir.join(format!("old.{i}"));
    let new = |i: usize| dir.join(format!("new.{i}"));
    for item in fs::read_dir(&dir)? {
        let file = item?.path();
        if file != journal && !(0..paths.len()).any(|i| file == old(i) || file == new(i)) {
            return Err(invalid());
        }
    }
    // 出现 old.3 后可能已有正式原件，必须交给原有的整套交付核验。
    if state == 3 && plain_path(&old(state), false)? {
        return Ok(());
    }
    let installing = !plain_path(&new(0), false)?;
    let mut restore = Vec::new();
    for (i, (entry, path)) in log.files.iter().zip(&paths).enumerate() {
        let staged = digest(&new(i))?;
        let saved = digest(&old(i))?;
        let current = digest(path)?;
        if staged.as_ref().is_some_and(|s| s != &entry.next) {
            return Err(invalid());
        }
        if installing {
            if state == 3
                || saved != entry.prior
                || current.as_ref().or(staged.as_ref()) != Some(&entry.next)
            {
                return Err(invalid());
            }
            if current.is_none() {
                restore.push((new(i), path));
            }
        } else {
            if staged.is_none()
                || saved.as_ref().or(current.as_ref()) != entry.prior.as_ref()
                || (current.is_some() && current != entry.prior)
            {
                return Err(invalid());
            }
            if saved.is_some() && current.is_none() {
                restore.push((old(i), path));
            }
        }
    }
    let next = if installing {
        paths[state].clone()
    } else {
        new(state)
    };
    if fs::metadata(&next)?.len() > 64 << 20
        || identity(&fs::read(next)?)? != (log.session.clone(), log.revision)
    {
        return Err(invalid());
    }
    if log.files[state].prior.is_some() {
        let prev = if plain_path(&old(state), false)? {
            old(state)
        } else {
            paths[state].clone()
        };
        if fs::metadata(&prev)?.len() > 64 << 20 || identity(&fs::read(prev)?)?.0 != log.session {
            return Err(invalid());
        }
    }
    let backup = work.join(format!(
        ".SVoxel_flow.recovered-{}",
        crate::workflow::new_id().map_err(io::Error::other)?
    ));
    for (from, to) in restore {
        retry(|| fs::hard_link(&from, to))?;
    }
    retry(|| fs::rename(&dir, &backup))?;
    eprintln!(
        "{}，中断备份保留在 {}",
        if installing {
            "已补齐预览"
        } else {
            "已恢复中断前的任务"
        },
        backup.display()
    );
    Ok(())
}

pub(super) fn publish(
    work: &Path,
    artifacts: &[(PathBuf, Vec<u8>)],
    check: impl FnOnce() -> io::Result<()>,
) -> Result<(), String> {
    let targets: Vec<_> = artifacts.iter().map(|(path, _)| path).collect();
    let pending = work.join(PENDING);
    if plain_path(&pending, true).map_err(|e| e.to_string())? {
        return Err(format!(
            "不能独占导出目录 {}，请保留并检查中断备份",
            pending.display()
        ));
    }
    // 只有完整写好的文件组能取得 pending 名称。暂存时中断不会阻塞原任务。
    let stage = work.join(format!(".SVoxel_flow.stage-{}", crate::workflow::new_id()?));
    let new = |i: usize| pending.join(format!("new.{i}"));
    let old = |i: usize| pending.join(format!("old.{i}"));
    let cleanup = || {
        for i in 0..artifacts.len() {
            for key in ["old", "new"] {
                let file = stage.join(format!("{key}.{i}"));
                if file.exists() {
                    let _ = retry(|| fs::remove_file(&file));
                }
            }
        }
        let _ = retry(|| fs::remove_file(stage.join(JOURNAL)));
        let _ = retry(|| fs::remove_dir(&stage));
    };
    let metadata = record(work, artifacts).map_err(|e| format!("无法记录任务文件组，{e}"))?;
    fs::create_dir(&stage).map_err(|e| e.to_string())?;
    let prepare = || -> io::Result<()> {
        fs::write(stage.join(JOURNAL), metadata)?;
        for (i, (_, bytes)) in artifacts.iter().enumerate() {
            fs::write(stage.join(format!("new.{i}")), bytes)?;
        }
        retry(|| fs::rename(&stage, &pending))
    };
    if let Err(e) = prepare() {
        cleanup();
        return Err(format!("无法暂存文件组，{e}"));
    }
    let mut moved = vec![false; artifacts.len()];
    let mut installed = 0;
    let commit = (|| -> Result<(), String> {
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
            retry(|| fs::rename(path, old(i)))
                .map_err(|e| format!("无法备份 {}，{e}", path.display()))?;
            moved[i] = true;
        }
        for (i, path) in targets.iter().enumerate() {
            retry(|| fs::rename(new(i), path))
                .map_err(|e| format!("无法写入 {}，{e}", path.display()))?;
            installed += 1;
        }
        for (path, expected) in artifacts {
            if !matches(path, expected) {
                return Err(format!("写入后回读不一致，{}", path.display()));
            }
        }
        check().map_err(|e| e.to_string())
    })();
    if let Err(err) = commit {
        let mut restored = true;
        for i in (0..targets.len()).rev() {
            if i < installed && retry(|| fs::rename(targets[i], new(i))).is_err() {
                restored = false;
            }
            if moved[i] && retry(|| fs::rename(old(i), targets[i])).is_err() {
                restored = false;
            }
        }
        if !restored {
            return Err(format!(
                "{err}。恢复未完成，请保留并检查 {}",
                pending.display()
            ));
        }
        retry(|| fs::rename(&pending, &stage))
            .map_err(|e| format!("{err}。已撤回，备份保留，{e}"))?;
        cleanup();
        return Err(format!("{err}。本次导出已撤回"));
    }
    match retry(|| fs::rename(&pending, &stage)) {
        Ok(()) => cleanup(),
        Err(e) => eprintln!("文件组已写入，临时目录 {} 清理失败，{e}", pending.display()),
    }
    Ok(())
}

/// 仅用于已核对过前后批准记录的最终交付。不同于普通重试，绝不认领陌生 pending。
pub(super) fn resume(work: &Path, out: &Path, artifacts: &[(PathBuf, Vec<u8>)]) -> io::Result<()> {
    let pending = work.join(PENDING);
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
