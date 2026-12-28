use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};
use svoxel::{build, parse, VERSION};

const EXAMPLE: &str = include_str!("../examples/curves.json");
// Keep the standalone executable and the distributed guide in sync.
const HELP: &str = include_str!("../使用说明.md");

fn load(path: &Path) -> Result<String, String> {
    let info = fs::metadata(path).map_err(|e| format!("{}，{e}", path.display()))?;
    if !info.is_file() || info.len() > 4 * 1024 * 1024 {
        return Err("请输入 4 MiB 以内的 JSON 文件".into());
    }
    fs::read_to_string(path).map_err(|e| format!("{}，请检查文件是否为 UTF-8，{e}", path.display()))
}

fn run() -> Result<(), String> {
    let base = env::current_exe()
        .map_err(|e| e.to_string())?
        .parent()
        .ok_or("无法定位程序目录")?
        .to_path_buf();
    let mut args = env::args_os().skip(1);
    let mut input = None;
    let mut out = base.join("output");
    let mut check = false;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--help" | "-h") => {
                print!("{HELP}");
                return Ok(());
            }
            Some("--version" | "-V") => {
                println!("SVoxel {VERSION}");
                return Ok(());
            }
            Some("--out") => out = PathBuf::from(args.next().ok_or("--out 后需要指定目录")?),
            Some("--check") => check = true,
            Some(s) if s.starts_with('-') => return Err(format!("未知参数 {s}")),
            _ if input.is_none() => input = Some(PathBuf::from(arg)),
            _ => return Err("每次接受一份 JSON 规格".into()),
        }
    }
    if input.is_none() {
        println!(r"将 JSON 拖到程序上可生成自己的设计。内置说明请运行 .\SVoxel.exe --help");
    }
    let default = base.join("SVoxel_examples").join("curves.json");
    let builtin = input.is_none() && !default.try_exists().map_err(|e| e.to_string())?;
    let file = input.unwrap_or(default);
    let stem = file
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or("文件名无效")?;
    let text = if builtin {
        EXAMPLE.to_owned()
    } else {
        load(&file)?
    };
    println!(
        "SVoxel {VERSION}   {}",
        if builtin {
            "内置曲线示例".to_owned()
        } else {
            file.display().to_string()
        }
    );
    let model = build(&parse(&text)?)?;
    println!(
        "通过   {} 个点，{} 条边，{} 条路径，{} 条共边，{} 个方块，尺寸 {:?}",
        model.point_count,
        model.edges.len(),
        model.paths.len(),
        model.shared_edges,
        model.block_count,
        model.size
    );
    for w in &model.warnings {
        println!("提示   {w}")
    }
    if check {
        return Ok(());
    }
    let artifacts = [
        ("schem", model.schematic()?),
        ("png", model.preview()?),
        (
            "audit.json",
            serde_json::to_vec(&model).map_err(|e| e.to_string())?,
        ),
    ];
    fs::create_dir_all(&out).map_err(|e| format!("不能创建 {}，{e}", out.display()))?;
    for (extension, bytes) in artifacts {
        let dest = out.join(format!("SVoxel_{stem}.{extension}"));
        if dest.is_symlink() {
            return Err(format!("输出位置是链接，跳过 {}", dest.display()));
        }
        fs::write(&dest, bytes).map_err(|e| format!("写入 {} 失败，{e}", dest.display()))?;
        println!("写入   {}", dest.display());
    }
    Ok(())
}

#[cfg(windows)]
fn standalone() -> bool {
    use std::io::IsTerminal;
    #[link(name = "kernel32")]
    extern "system" {
        fn GetConsoleProcessList(ids: *mut u32, count: u32) -> u32;
    }
    let mut id = 0;
    // SAFETY: one writable DWORD is supplied. Only pause for a new console
    // created by Explorer, never when called by a parent terminal or pipe.
    io::stdin().is_terminal()
        && io::stdout().is_terminal()
        && unsafe { GetConsoleProcessList(&mut id, 1) == 1 }
}
#[cfg(not(windows))]
fn standalone() -> bool {
    false
}

fn main() -> ExitCode {
    let code = match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("SVoxel 错误   {e}");
            ExitCode::FAILURE
        }
    };
    if standalone() {
        print!("按回车键关闭窗口…");
        let _ = io::stdout().flush();
        let _ = io::stdin().read_line(&mut String::new());
    }
    code
}
