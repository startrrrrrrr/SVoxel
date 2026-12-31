mod build_windows;

fn main() -> std::io::Result<()> {
    build_windows::embed("svoxel", "SVoxel", "SVoxel", "")
}
