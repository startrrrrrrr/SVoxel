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
        return Err("不接受 --out。正式成果固定写入程序旁的 output，请移除该参数。".into());
    }
    let step = match args.as_slice() {
        [] => return show_guide(),
        [arg] if arg == "--help" || arg == "-h" => return show_guide(),
        [arg] if arg == "--version" || arg == "-V" => {
            println!("SVoxel {VERSION}");
            return Ok(());
        }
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
        _ => return Err("每次只执行一个动作。请按 --start、--drawing、--plan、--preview、--review 操作，批准后仅可 --verify。".into()),
    };
    workflow::run(step)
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
