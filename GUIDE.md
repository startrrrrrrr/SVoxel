# SVoxel 1.4.0 使用与构建指南

[项目简介](README.md) · [非商业共享许可](LICENSE) · [建筑展示](docs/gallery.md) · [技术架构](docs/architecture.md)

## 下载与校验

在 [GitHub Releases](https://github.com/startrrrrrrr/SVoxel/releases) 选择 `v1.4.0` 的 Windows x64 ZIP 和 `.zip.sha256` 文件。把两个文件放在同一目录，在该目录打开 PowerShell。校验不通过时请停止解压并重新下载。

```powershell
$zip = 'svoxel-v1.4.0-win64.zip'
$expected = ((Get-Content -LiteralPath "$zip.sha256" -Raw).Trim() -split '\s+')[0]
if ((Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash -ne $expected) {
    throw 'SHA-256 mismatch'
}
Expand-Archive -LiteralPath $zip -DestinationPath .\
```

解压前请确认目标位置没有同名旧目录。包内 `SHA256SUMS.txt` 列出出厂文件摘要，默认不包含清单自身。已有工作区请先阅读[迁移说明](workbench/协作协议.md)。

## 选一个起点

解压 `svoxel-v1.4.0-win64.zip` 到可写位置，在同时看到 `SVoxel.exe` 和 `SVoxelWB.exe` 的目录打开 PowerShell。初次使用可以先在工作台练习。无需联网、安装 Rust 或配置模型服务。使用外部 AI 时，由你选择客户端并提供必要的本机文件和命令权限。

| 要做的事 | 入口 | 预期结果 |
| --- | --- | --- |
| 打开示例 | 双击 `SVoxelWB.exe`，导入 `examples/workbench/` 中的一对文件 | 2 层、8 个功能区、2,264 个非空气方块 |
| 预览新构件 | 在空白工作区导入 `pavilion.geometry.json`，或在原始住宅导入 `roof.geometry.json` | [两份练习](examples/workbench/)分别新增 804 格、改动 1,078 格 |
| 添加模组 | 工作台底栏“导入 MOD”可多选 JAR，或直接放进程序旁的 `mods/` | 工作台自动更新方块索引和代表色。点“刷新”可查看结果 |
| 修一扇窗 | 按[工作台教程](workbench/README.md)导入 `window.patch.json` | 预览新增 1 格，保留后有 2,265 格，可撤销 |
| 让 AI 协助精修 | 载入工作台文件对，点击“复制 AI 接入指令” | 先核对编号、版本、锁区与权限。修改需单独提出 |
| 生成新稿 | 用 `SVoxel.exe --project 项目名 --start` 初始化 | 得到任务号和十步说明，下一步先提交规划图 |

```powershell
.\SVoxel.exe --version
.\SVoxelWB.exe --version | Out-String
.\SVoxelWB.exe --check-pair .\examples\workbench\building.schem .\examples\workbench\building.regions.json | Out-String
.\SVoxelWB.exe --open .\examples\workbench\building.schem .\examples\workbench\building.regions.json
```

两条版本命令都应返回 `1.4.0`。检查命令成功时，输出中应有 `ok=true`、`status=ready`、`levels=2`。窗口程序的文本结果请通过管道读取。

## 生成一座新建筑

`SVoxel.exe` 负责本地计算，设计和复核由外部 AI 或操作者负责。目标为 Minecraft Java 1.21.1，输出 Sponge Schematic v3。双击生产端可阅读内嵌的[使用说明](使用说明.md)。

程序内置 Java 1.21.1 的 1,060 个原版方块 ID。两个程序放在一起时共用旁边的 `mods/`。工作台可在编辑期间[导入模组](workbench/README.md#打开工作台后添加模组)。程序只读 JAR 里的客户端资源。用 `--blocks` 查找方块，`--block "minecraft:oak_log[axis=y]"` 确认状态。模组资源清单不能证明目标游戏已注册对应方块。预览为代表色，投影写入真实 ID 与状态。

推荐把程序放入可写目录，用一个名称对应一栋建筑。多个委托共用 EXE 和 `mods/`。以下命令初始化“潮汐小屋”。

```powershell
.\SVoxel.exe --project 潮汐小屋 --start
```

把规划图和输入文件放入 `workspace/潮汐小屋/`。后续命令都沿用同一个 `--project 潮汐小屋` 前缀，例如 `.\SVoxel.exe --project 潮汐小屋 --drawing`。传入的文件名以任务目录为准。再次开始同名任务会显示进度，已交付任务只允许核对。新委托请使用新名称。

原有单任务命令仍可用。省略 `--project` 时程序所在目录就是任务目录。以下命令只读取版本或帮助。

```powershell
.\SVoxel.exe --version
.\SVoxel.exe --help
.\SVoxel.exe --measure-help
```

先阅读[使用说明](使用说明.md)和[几何测量协议](几何测量.md)。先绘制并提交 `规划图.svg`。除明确的白模委托外，先查原版和模组方块，按风格选材，再用任务号和图号填写统一设计。线框经一次批准交付，结构任务还要复核实体。门窗洞口默认留空，需要玻璃或门扇时显式指定方块。程序不自动生成家具或照明。

**复核时修正单格。** 使用含 `{"op":"cell","at":[12,2,4],"neighbors":true}` 的测量请求读取原状态。再按[使用说明第 4 节](使用说明.md)用 `--review review.json` 提交 `decision=revise` 和 `block_edits`。新预览保留几何设计，修订可用 `changes` 比较，确认后用新稿号批准。本步骤用于最终批准前的修订。批准后可在工作台编辑交付副本。

| 想了解的功能 | 设计样例 | 查询样例 |
| --- | --- | --- |
| 指定原木、木板、石砖 | [木构门廊](examples/materials/wood.json) | `--blocks planks` |
| 出檐距离、角度及宽度覆盖 | [墙与屋檐](examples/measure/eave.json) | [当前稿](examples/measure/query.json) 和 [退回改稿后的对比](examples/measure/compare.json) |
| 空间分区、开口与可达性 | [两层住宅](examples/space_house.json) | [实体预览后的通行测量](examples/measure/walk.json) |
| 曲面构造 | [六个曲面示例](examples/surfaces/) | 预览后用 `list` 查询当前对象编号 |

统一设计样例中的 `session` 和 `drawing_id` 是占位符。请在任务目录内编辑副本。`examples` 根目录的 `curves.json`、`eave_17.json`、`house.json` 和 `profiles.json` 为旧线框输入，仅配合显式 `svoxel.frame.v1` 流程使用。[曲线字段参考](curves.schema.json)只说明线框字段。

最终成果位于任务目录的 `output`，包含 `SVoxel_frame.schem`、`SVoxel_frame.png` 和 `SVoxel_frame.audit.json`。保留 `规划图.svg` 与 `.svoxel`，方便通过 `.\SVoxel.exe --verify` 核对。命名项目核对时也需保留项目前缀。

### 每步都沿用同一个项目名

下面的命令按阶段执行。每次先准备该行要求的输入，查看返回结果后再继续。`--start` 返回任务号，`--drawing` 返回图号，复核要用当次预览给出的稿号。

| 阶段 | 在程序目录运行 | 核对内容 |
| --- | --- | --- |
| 准备图纸 | `.\SVoxel.exe --project 潮汐小屋 --drawing` | 先把核对后的 `规划图.svg` 放入项目目录 |
| 提交统一设计 | `.\SVoxel.exe --project 潮汐小屋 --plan design.json` | 图号和任务号均来自本次项目 |
| 查看主体 | `.\SVoxel.exe --project 潮汐小屋 --preview` | 查看线框图，按需测量错格、跨度和高差 |
| 提交复核 | `.\SVoxel.exe --project 潮汐小屋 --review review.json` | 按当前稿写明判断与依据。结构任务第一稿通过后自动生成实体待审稿 |
| 复核实体 | 同一条 `--review` 命令 | 重新核对实体，使用新稿号和新意见。仅线框任务跳过这一步 |
| 核验交付 | `.\SVoxel.exe --project 潮汐小屋 --verify` | 核对正式原件与归档。交付中断时保留现场再核验 |

## 去哪里找结果

| 目录或文件 | 用途 |
| --- | --- |
| `workspace/潮汐小屋/output/` | 正式投影、PNG 和审计 JSON。不要在这里另存修改 |
| `建筑库/潮汐小屋__任务号/manifest.json` | 交给下游工具的清单。看 `stage` 区分主体线框与实体 |
| `建筑库/潮汐小屋__任务号/workbench/` | 实体的工作台副本，必须同时保留模型和分区 JSON |
| `协作工作区/建筑-编号/state.json` | 由复制指令功能自动建区时的入口。手动建区使用自行选择的目录 |
| 在工作台“成对另存”选择的新目录 | 修订后的模型和分区。继续协作请另行保存完整工作区 |

**从零起建或局部改形。** 在支持局部几何的工作台左上角新建空白工作区，或载入文件对。在工作区菜单选择“导入局部几何并预览”。[亭子与屋顶样例](workbench/README.md#局部几何)对应从零构建和替换旧构件两种情况。AI 使用 `preview_geometry`，保留前请核对增删范围及分区。

**让 AI 精修。** 在工作台复制接入指令，粘贴给能在本机执行命令的 AI。比对工作区编号和最近访问。可以先要求“读出西窗的方块和锁区，只提交一格玻璃的预览，由我决定是否保留”。普通调用显示单次验证，持续在线需要[客户端应答](workbench/协作协议.md)。连接状态不会改变权限，区域授权在断线后仍保留。注意“只改这里”限制修改范围，区域授权另从共享工作区菜单设置。

**共享工作区升级**　1.4.0 仅打开由 1.4.0 创建的 `svoxel.workspace.v4` 工作区。旧测试构建即使同为 v4，也要迁移。请先备份完整工作区，在原版工作台复核待审候选，使用“成对另存”保存同一稿的 `.schem` 和 `.regions.json`。将新版解压到新的可写目录，用这两个文件新建工作区。旧锁区、授权、待审候选与撤销历史留在原目录。请重新设置保护区和授权，重新复制 AI 接入指令，确保命令端与窗口使用同一套程序。

### 交给 MAI 等下游工具

最终批准并回读通过后，程序自动生成 `建筑库/项目名__任务号/manifest.json`。每栋建筑都有独立的模型、预览、审计和图纸。目录可整体移动。MAI 可按[建筑归档协议](建筑归档.md)读取所需数据。原始任务、模组 JAR 和历史草稿留在本机。分享建筑前请检查图纸和审计中的需求文字。

## 统一设计

按任务名运行 `--start`，按[十步建筑构思流程](使用说明.md)先比选方案。AI 在任务目录绘制 `规划图.svg`，把候选草图、选案理由、各层平面、关键剖面和主要立面放在同一张工作图上。图纸核对后执行 `--drawing` 取得 drawing_id，再进入第 8 步选材。程序核对图纸格式、提交顺序与内容版本，不评价构图。可用 `--start` 读取全部说明。

只有用户明确要求白模才能跳过方块检索和风格选材。其他任务即使没指定材质，AI 也要主动用 `--blocks` 查看 `mod_namespaces` 和警告，分别检索原版和本地模组，用 `--block` 核对候选及最终状态。根据建筑风格、构件用途和用户限制自主取舍，在 `plan` 中记录依据。没有可用模组时照常选择原版。明确白模时默认统一用白色混凝土。

第 9 步给路径、楼板、实体墙与曲面写明 `block`。第 10 步按预览输出的 `material_counts` 和几何记录逐稿复核，意见写入 `review.reason`。程序统计实际用量，AI 负责风格判断，程序不强制使用模组或为材料搭配评分。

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

每个命令需要上一步的结果。使用说明中有方案、线框和复核意见的格式。上例省略项目前缀，使用默认单任务目录。双击只显示说明，拖入 JSON 只请求预览。approve 才会生成投影，revise 要求返修。重复 --start 仅显示现有进度。批准后永久关闭任务，不能重置或继续，禁止附加其他阶段或衍生物。

正式输出固定在任务目录的 output，仅有 SVoxel_frame.schem、SVoxel_frame.png、SVoxel_frame.audit.json。原有文件不会被替换。工作快照位于同级 .svoxel。程序不接受 --out。批准时自动回读核对，交付后可用 `.\SVoxel.exe --verify` 核对原件与建筑库。正常核验只读，最终交付中断时会核对同稿备份并补交，遇到冲突保留现场。外部 AI 的命令执行和文件权限须由宿主管理。

[字段参考](curves.schema.json)和[几何示例](examples/)用于编写线框。旧线框和统一设计都可在路径指定 block。实体曲面需要按方向连接所引用的路径。工作文件仅用于本地协同与防止串稿，不能认证 AI 身份或证明复核质量。程序不调用在线模型。

[方块数据说明](data/README.md)列出内置方块表的来源和范围。[第三方声明](THIRD_PARTY_NOTICES.txt)列出 Windows x64 版所用的依赖及其许可。

## 从源码编译

以下构建命令均在源码根目录执行。使用 Windows 发行包时，请先进入包内的 `source/` 目录。

在 Git 源码根目录或完整发布包的 `source/` 下操作，需有 `Cargo.toml`、`workbench/Cargo.toml` 和 `build_icon.rs`。使用稳定版 Rust 和对应 C++ 链接工具。Windows x64 MSVC 目标启用了静态 C 运行库。要写入 Windows 文件版本信息，请使用带 Windows SDK 的 x64 开发者终端，或将环境变量 `RC` 指向 `rc.exe`。两个程序的版本分别来自根目录和 `workbench/` 下的 `Cargo.toml`。

```powershell
cargo build --locked --release
cargo test --locked --release
cargo clippy --locked --all-targets -- -D warnings
cargo build --manifest-path workbench/Cargo.toml --locked --release
cargo test --manifest-path workbench/Cargo.toml --locked --release
cargo clippy --manifest-path workbench/Cargo.toml --locked --all-targets -- -D warnings
```

工作台有独立锁文件。未设置 `CARGO_TARGET_DIR` 时，生产端生成 `target/release/svoxel.exe`，工作台生成 `workbench/target/release/SVoxelWB.exe`。把两者放到同一个可写目录，保留 `examples/` 和 `workbench/` 下的协议及可选客户端。只使用生产端时可以省略后三条命令。普通工作台测试包括随包教程用例。完整验收另需测试资料，参见[Windows 验收说明](workbench/qa/README.md)。

src/main.rs 处理命令行。src/workflow.rs 管理流程并调用内部编码器，src/workflow/handoff.rs 管理命名项目和归档。src/blocks/ 读取方块表、模组资源和预览颜色，src/frame.rs 处理路径选材及引用统计。src/output.rs 负责固定交付目录的检查、成组提交、回读与失败回滚。src/spec.rs、curves.rs、voxel.rs、lib.rs 负责读取和计算几何，preview.rs 和 export.rs 分别负责图像和投影。
