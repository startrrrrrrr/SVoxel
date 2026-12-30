use std::{
    env,
    io::{self, Write},
    process::ExitCode,
};
use svoxel::{
    workflow::{self, Action, GUIDE},
    VERSION,
};

fn run() -> Result<(), String> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args
        .iter()
        .any(|s| s == "--out" || s.to_string_lossy().starts_with("--out="))
    {
        return Err("不接受 --out。正式成果固定写入任务目录的 output，请移除该参数。".into());
    }
    let (project, args) = match args.as_slice() {
        [flag, name, tail @ ..] if flag == "--project" && !tail.is_empty() => {
            (Some(name.to_str().ok_or("项目名须为有效文本")?), tail)
        }
        [flag, ..] if flag == "--project" => {
            return Err("示例：SVoxel.exe --project 潮汐小屋 --start".into())
        }
        args => (None, args),
    };
    let step = match args {
        [] => return show_guide(),
        [arg] if arg == "--help" || arg == "-h" => return show_guide(),
        [arg] if arg == "--version" || arg == "-V" => {
            println!("SVoxel {VERSION}");
            return Ok(());
        }
        [arg] if arg=="--blocks"=>return print_json(svoxel::blocks::list("",0)?),
        [arg,filter] if arg=="--blocks"=>return print_json(svoxel::blocks::list(&filter.to_string_lossy(),0)?),
        [arg,filter,offset] if arg=="--blocks"=>return print_json(svoxel::blocks::list(&filter.to_string_lossy(),offset.to_string_lossy().parse().map_err(|_|"offset 应为非负整数")?)?),
        [arg,id] if arg=="--block"=>return print_json(svoxel::blocks::query(&id.to_string_lossy())?),
        [arg] if arg == "--measure-help" => {
            print!("{}", workflow::MEASURE_GUIDE);
            return Ok(());
        }
        [flag, file] if flag == "--measure" => Action::Measure(file.into()),
        [arg] if arg == "--start" => Action::Start,
        [arg] if arg == "--drawing" => Action::Drawing,
        [arg] if arg == "--preview" => Action::DesignPreview,
        [arg] if arg == "--verify" => Action::Verify,
        [flag, path] if flag == "--plan" => Action::Plan(path.into()),
        [flag, path] if flag == "--preview" => Action::Preview(path.into()),
        [flag, path] if flag == "--review" => Action::Review(path.into()),
        [path] if !path.to_string_lossy().starts_with('-') => Action::Preview(path.into()),
        _ => return Err("每次只执行一个动作。请按 --start 的说明交图、选材、建模和复核，批准后用 --verify 核对。".into()),
    };
    workflow::run_project(step, project)
}

fn print_json(v: serde_json::Value) -> Result<(), String> {
    println!("{v}");
    Ok(())
}
fn show_guide() -> Result<(), String> {
    print!("{GUIDE}");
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
