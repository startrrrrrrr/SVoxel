//! 两个 Windows 程序共享版本、图标和资源编译步骤。对话框仅由工作台传入。
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::Command,
};
#[path = "build_icon.rs"]
mod build_icon;

pub fn embed(target: &str, binary: &str, description: &str, extra: &str) -> io::Result<()> {
    for file in ["build.rs", "Cargo.toml", file!()] {
        println!("cargo:rerun-if-changed={file}");
    }
    println!(
        "cargo:rerun-if-changed={}",
        Path::new(file!()).with_file_name("build_icon.rs").display()
    );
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
            VALUE "FileDescription", "{description}\0"
            VALUE "FileVersion", "{version}\0"
            VALUE "OriginalFilename", "{binary}.exe\0"
            VALUE "ProductName", "{description}\0"
            VALUE "ProductVersion", "{version}\0"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x0409, 1200
    END
END
{extra}"#
    );
    fs::write(out.join("version.rc"), contents)?;
    let rc = env::var_os("RC").unwrap_or_else(|| "rc.exe".into());
    let result = Command::new(rc)
        .current_dir(&out)
        .args(["/nologo", "/fo", "version.res", "version.rc"])
        .status();
    match result {
        Ok(status) if status.success() => println!(
            "cargo:rustc-link-arg-bin={target}={}",
            out.join("version.res").display()
        ),
        // Plain Rust builds may have a linker but no Windows SDK tools on PATH.
        Err(e)
            if extra.is_empty()
                && e.kind() == io::ErrorKind::NotFound
                && env::var_os("RC").is_none() =>
        {
            println!("cargo:warning=rc.exe unavailable, skipping Windows version metadata");
        }
        Ok(status) => return Err(io::Error::other(format!("rc.exe exited with {status}"))),
        Err(e) => return Err(e),
    }
    Ok(())
}
