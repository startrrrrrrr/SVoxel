# SVoxel 1.1.0

SVoxel 从同一份三维点、曲线与分区数据构造 Minecraft 建筑线框及基础实体。设计与复核由外部 AI 完成。程序提供预览和原始几何数据，只按提交顺序和稿件一致性控制交付。

## Windows x64 快速开始

从 GitHub Releases 下载 `svoxel-v1.1.0-win64.zip`，解压后使用 `SVoxel.exe`。目标为 Minecraft Java 1.21.1，输出 Sponge Schematic v3。运行发布包无需安装 Rust。程序本地计算，设计和复核由外部 AI 或操作者负责。

每个委托单独准备一个可写的文件夹，复制一份干净的 `SVoxel.exe` 到其中。让 AI 在新目录中先运行 `--start` 并按返回的说明工作。下面三条只读命令可以直接在解压目录中执行。

```powershell
.\SVoxel.exe --version
.\SVoxel.exe --help
.\SVoxel.exe --measure-help
```

先阅读[使用说明](使用说明.md)和[几何测量协议](几何测量.md)。任务开始后，先绘制 `规划图.svg` 并交图，再使用当前任务号和图号填写统一设计。线框经一次批准交付，结构任务还要复核实体。门窗洞口保留为空，当前版本不安装玻璃、门扇，也不生成家具或照明。

| 想了解的功能 | 设计样例 | 查询样例 |
| --- | --- | --- |
| 出檐距离、角度及宽度覆盖 | [墙与屋檐](examples/measure/eave.json) | [当前稿](examples/measure/query.json) 和 [退回改稿后的对比](examples/measure/compare.json) |
| 空间分区、开口与可达性 | [两层住宅](examples/space_house.json) | [实体预览后的通行测量](examples/measure/walk.json) |
| 曲面构造 | [六个曲面示例](examples/surfaces/) | 预览后用 `list` 查询当前对象编号 |

统一设计样例中的 `session` 和 `drawing_id` 是占位符。请在任务目录内编辑副本。`examples` 根目录的 `curves.json`、`eave_17.json`、`house.json` 和 `profiles.json` 为旧线框输入，仅配合显式 `svoxel.frame.v1` 流程使用。[曲线字段参考](curves.schema.json)只说明线框字段。

最终成果位于任务程序旁的 `output`，包含 `SVoxel_frame.schem`、`SVoxel_frame.png` 和 `SVoxel_frame.audit.json`。保留 `规划图.svg` 与 `.svoxel`，方便通过 `.\SVoxel.exe --verify` 核对。最终批准后该任务关闭，其他委托请使用新的程序目录。

## 统一设计

在独立程序目录运行 `--start`，按[九步建筑构思流程](使用说明.md)先比选方案。AI 在程序旁绘制 `规划图.svg`，把候选草图、选案理由、各层平面、关键剖面和主要立面放在同一张工作图上。图纸核对后执行 `--drawing` 取得 drawing_id，再开始转译。程序核对图纸格式、提交顺序与内容版本，不评价构图。只拿到 EXE 也能用 --start 读取全部说明。

将本次 session、drawing_id、设计意图、主体、空间分界和楼板合写入 design.json，执行 --plan design.json 与不带文件参数的 --preview。可参考[两层样例](examples/space_house.json)。第一次复核决定是否接受主体。对 target 为 structure 的任务，第一次批准自动生成第二稿，复核实体后才正式交付。程序从几何数据生成的 .svoxel/SVoxel_levels.svg 供对照规划图使用，最终审计包含主体边和 building.fills 的填充记录。

楼层平面支持闭合曲线、分区线、共用隔墙、洞口和梯井。使用高度为零的独立楼板表达平屋面。使用 faces 指定坡屋面和其他曲面，洞口保持开放。主体生成与实体化保持相同坐标。src/geometry.rs 解析共享点集并求值，src/building.rs 组织生成阶段，src/layout.rs 处理格网分区、楼板、墙和分层图。

## 按需几何测量

在已有预览和提交复核意见之间，运行 `--measure-help` 查看[完整协议](几何测量.md)，运行 `--measure query.json` 获取当前稿的 JSON 测量值。命令只读，无需额外服务。程序不为建筑打分或自动修形，原有批准、验证和交付流程不变。

[墙与水平檐面](examples/measure/eave.json)和[对应查询](examples/measure/query.json)演示了 1.5 格的法向挑出量、90° 的面面夹角及完整墙宽覆盖。先按 --start 完成图纸，使用真实 session 和 drawing_id 提交设计。面和线基于连续采样，通行与实体体积基于实际方块。修订时可返回变化的对象、尺寸差值和两稿间的关系增量。

## 参数与几何关系

三维坐标可以直接写，也可由参数、局部坐标系、偏移、弧长位置、相切控制柄和刚性变换推导。指定实例能复用点、边和有向路径。曲面始终显式声明。参考[两跨参数化飞檐](examples/surfaces/06_parametric_eave.json)。统一设计会检查明确声明的闭合与相切约束，允许未声明平滑的折角和开放边。

## 有向路径与曲面

在同一份 svoxel.building.v1 设计中设置 target 为 structure。floors 和 faces 可单独提供，也可组合。线框批准后才生成各面的方块。可运行示例包括[带孔墙](examples/surfaces/01_planar.json)、[直纹面](examples/surfaces/02_ruled.json)、[旋转穹顶](examples/surfaces/03_revolve.json)、[四边界屋面](examples/surfaces/04_coons.json)和[共脊分片](examples/surfaces/05_shared_roof.json)。

src/surface/mesh.rs 沿浮点曲线采样和弧长构面。refine.rs 根据几何误差细分，seams.rs 对齐共边顶点。raster.rs 只用 Triangle–AABB SAT 对闭盒取格。半格平面覆盖两层，原 DDA 线框和材质优先。旧输入移除 faces 中的 coverage 字段后重新预览。实体预览、审计、投影和校验使用同一份合并结果。仅声明曲面时没有分层图。详见[使用说明](使用说明.md)。

提交时核对关键字段。疑似拼写错误会提示完整路径并退回，额外附注会给出提示。检查退出码并按提示修订，程序不会替换字段。图纸改动后重交 --drawing，使用新图号重新提交设计和复核。保留规划图.svg 供 --verify 核对。仅线框的新设计也走同一流程，选择 target 为 frame。

## 显式旧线框兼容

旧线框 plan.json 与 frame.json 均须显式指定 svoxel.frame.v1。缺少或拼错 schema 将退回。旧线框输入也先比选并画图。第一阶段仅保留建筑主体线框。AI 对照需求和规划图检查实际图像与格点，自行选择保留或返修。程序不判断风格、结构是否合理、家具、门窗或装饰。

```powershell
.\SVoxel.exe --start
# 在程序旁完成并核对规划图.svg
.\SVoxel.exe --drawing
# 拿到 drawing_id 后，按图编写带任务号和图号的 plan.json 与单独的 frame.json
.\SVoxel.exe --plan .\plan.json
.\SVoxel.exe --preview .\frame.json
.\SVoxel.exe --review .\review.json
```

每个命令需要上一步的结果。使用说明中有方案、线框和复核意见的格式。同一程序目录只承接一项委托。由用户或受控应用为新任务单独准备干净的程序目录。双击只显示说明，拖入 JSON 只请求预览。approve 才会生成投影，revise 要求返修。重复 --start 仅显示现有进度。批准后永久关闭任务，不能重置或继续，禁止附加其他阶段或衍生物。

正式输出固定在程序旁的 output，仅有 SVoxel_frame.schem、SVoxel_frame.png、SVoxel_frame.audit.json。原有文件不会被替换。工作快照位于同级 .svoxel。程序不接受 --out。批准时自动回读核对，交付后可用 `.\SVoxel.exe --verify` 根据快照复算原件并检查多出、缺失或变更的文件，不重新写入。外部 AI 的命令执行和文件权限须由宿主管理。

[字段参考](curves.schema.json)和[几何示例](examples/)用于编写线框。旧线框的路径附注只用于分组和颜色。实体曲面需要按方向连接所引用的路径。工作文件仅用于本地协同与防止串稿，不能认证 AI 身份或证明复核质量。程序不调用在线模型。

## 从源码编译

使用稳定版 Rust 和对应 C++ 链接工具。Windows x64 MSVC 目标启用了静态 C 运行库。要写入 Windows 文件版本信息，请使用带 Windows SDK 的 x64 开发者终端，或将环境变量 `RC` 指向 `rc.exe`。版本号由 `Cargo.toml` 统一提供。

```powershell
cargo build --locked --release
cargo test --locked --release
cargo clippy --locked --all-targets -- -D warnings
```

src/main.rs 处理命令行。src/workflow.rs 管理流程并调用内部编码器。src/frame.rs 只提供颜色和引用统计。src/output.rs 负责固定交付目录的检查、成组提交、回读与失败回滚。src/spec.rs、curves.rs、voxel.rs、lib.rs 负责读取和计算几何，preview.rs 和 export.rs 分别负责图像和投影。
