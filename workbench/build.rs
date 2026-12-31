// Keep the Windows Explorer version in sync with the standalone workbench.
use std::{env, fs, io, path::PathBuf, process::Command};
#[path = "../build_icon.rs"]
mod build_icon;

fn main() -> io::Result<()> {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../build_icon.rs");
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-env-changed=RC");
    if env::var("TARGET").as_deref() != Ok("x86_64-pc-windows-msvc") || !cfg!(windows) {
        return Ok(());
    }

    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let version = env!("CARGO_PKG_VERSION");
    let numbers = format!(
        "{},{},{},0",
        env!("CARGO_PKG_VERSION_MAJOR"),
        env!("CARGO_PKG_VERSION_MINOR"),
        env!("CARGO_PKG_VERSION_PATCH")
    );
    build_icon::write(&out)?;
    let contents = format!(
        r#"#pragma code_page(65001)
101 ICON "voxel.ico"
1 VERSIONINFO
FILEVERSION {numbers}
PRODUCTVERSION {numbers}
FILEOS 0x40004L
FILETYPE 1
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904B0"
        BEGIN
            VALUE "FileDescription", "SVoxel 3D Workbench\0"
            VALUE "FileVersion", "{version}\0"
            VALUE "OriginalFilename", "SVoxelWB.exe\0"
            VALUE "ProductName", "SVoxel 3D Workbench\0"
            VALUE "ProductVersion", "{version}\0"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x0409, 1200
    END
END
201 DIALOGEX 0, 0, 345, 112
STYLE 0x80C808C0
CAPTION "SVoxel"
FONT 10, "Microsoft YaHei UI"
BEGIN
    LTEXT "", 101, 12, 8, 320, 35
    EDITTEXT 102, 12, 44, 320, 21, 0x50810080
    DEFPUSHBUTTON "确定", 1, 193, 81, 66, 21
    PUSHBUTTON "取消", 2, 266, 81, 66, 21
END
"#
    );
    fs::write(out.join("version.rc"), contents)?;
    let rc = env::var_os("RC").unwrap_or_else(|| "rc.exe".into());
    let result = Command::new(rc)
        .current_dir(&out)
        .args(["/nologo", "/fo", "version.res", "version.rc"])
        .status();
    match result {
        Ok(status) if status.success() => println!(
            "cargo:rustc-link-arg-bin=SVoxelWB={}",
            out.join("version.res").display()
        ),
        Ok(status) => return Err(io::Error::other(format!("rc.exe exited with {status}"))),
        Err(e) => return Err(e),
    }
    Ok(())
}
