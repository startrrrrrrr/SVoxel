#[path = "../build_windows.rs"]
mod build_windows;

const DIALOG: &str = r#"201 DIALOGEX 0, 0, 345, 112
STYLE 0x80C808C0
CAPTION "SVoxel"
FONT 10, "Microsoft YaHei UI"
BEGIN
    LTEXT "", 101, 12, 8, 320, 35
    EDITTEXT 102, 12, 44, 320, 21, 0x50810080
    DEFPUSHBUTTON "确定", 1, 193, 81, 66, 21
    PUSHBUTTON "取消", 2, 266, 81, 66, 21
END
"#;

fn main() -> std::io::Result<()> {
    build_windows::embed("SVoxelWB", "SVoxelWB", "SVoxel 3D Workbench", DIALOG)
}
