# SVoxel 1.0.0

SVoxel 把三维点和有向曲线转换为 Minecraft 建筑线框。建筑构思、风格和布局由设计者或外部 AI 决定。程序检查指定的连接、闭合和相切关系，输出轴测预览、审计报告和 Sponge v3 线框文件。当前版本不填充墙面、楼板或屋面。

## 使用

阅读[中文使用说明](使用说明.md)，或在发布包目录运行 `.\SVoxel.exe --help`。这份说明在编译时嵌入 EXE，包含 AI 设计步骤、示例、几何约定和导出限制。输入采用 `svoxel.curves.v1`，请参照[字段定义](curves.schema.json)和[曲线示例](examples/)。

双击程序可运行默认示例。把自己的 JSON 拖到 EXE 上即可生成设计。发布包的 `SVoxel_examples/` 存放三个示例和字段定义。程序默认把结果写入 EXE 旁的 `output/`。

## 从源码编译

使用稳定版 Rust 和对应 C++ 链接工具。仓库的 .cargo/config.toml 为 Windows x64 MSVC 启用静态 C 运行库，测试机无需另装 Visual C++ 运行库。在仓库根目录运行以下命令。仓库示例位于 `examples/`，运行时只需要 EXE 和你的输入文件。

```powershell
cargo build --locked --release
cargo test --locked --release
cargo clippy --locked --all-targets -- -D warnings
cargo run --locked --release -- examples/profiles.json --out output
```

若已配置 CARGO_TARGET_DIR，产物在对应目录的 release 子目录。源码入口在 src/main.rs。规格、曲线求值、方块化、连接审计、导出和预览分别在 src/spec.rs、src/curves.rs、src/voxel.rs、src/lib.rs、src/export.rs 和 src/preview.rs。
