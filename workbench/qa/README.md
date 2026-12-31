# Windows 验收

## 回归结果

### 1.4.0 · Windows x64

本轮使用 Windows 11 x64，Rust MSVC，锁定依赖并从空构建目录编译 Release。生产端和工作台的 `--version`、Windows 文件版本、产品版本均为 `1.4.0`。两个工程通过 `cargo fmt --check` 和全目标 Clippy 检查，按警告即失败执行。

| 验收范围 | 本机结果 |
| --- | --- |
| 自动化测试 | 生产端 133 项、工作台 59 项通过，含 6 项外部样例测试。 |
| 从方案到另存 | 以两层住宅为基准，经过规划图、方块库、线框、实体、测量、两次确认及 `--verify`。工作台同机接入后预览一格玻璃，使用实窗自动化执行保留、撤销、重做、成对另存、重开和分区确认。 |
| 导出内容 | 原稿 2,264 格，改稿 2,265 格。逐格比较只新增 `[0,2,11]` 的玻璃。西墙洞口登记同步变化，2 层 8 个功能分区未变。工作稿 `needs_review`，确认分区另存后 `ready`。 |
| 建筑回放 | 16 栋建筑的原始投影摘要均与基线一致。独立解析成对副本，112,526 个非空气格一致。384 组共同支持的通行查询结果一致。 |
| 文件对与迁移 | 39 组有效配对通过，30 组异常输入按预期拒绝。旧正式工作区 v2、旧测试工作区 v4 与本版双向访问均拒绝，原文件不变。通过原工作台成对另存后可在 1.4.0 新建工作区。 |
| 协作与局部几何 | 玉虹大厦 78 格候选新增 28、移除 46、替换 4。128 轮实窗同步无漏更。验证断开保留候选、锁区冲突、撤销与重做，以及局部屋面和空白亭子。 |
| 稳定性 | 1,025 轮预览、读取、放弃，0 次操作失败，形成 32 份归档。另测 96 轮双进程竞争、10 次短占用、10 次持续占用与解除重试、6 次创建中断后原路径恢复。 |
| 修复回归 | 复测工作区回执错配、缺件重放、拒绝登记表回滚。18 次有限面判定、8 次单格修订后重新登记、23 个静态 SVG 用例均通过。 |
| 模组 | 检验导入、同名替换、资源列表刷新和文件占用恢复。首次并行验收有一次导入对话框等待超时，随后单独运行原脚本 3 次均通过。未确定首轮超时原因。 |

**验收边界**　游戏内 Axiom 导入由项目维护者实测并反馈通过。上述本机验收未另行启动游戏，不能据此确认任意模组或服务器组合。首次工作台测试误用了同模型的另一个文件对，换回原始 `gallery-07@r1` 后通过，未修改测试断言。旧交接包的两份外部校验脚本在本机不可用，改用只读解析程序核对 NBT、分区摘要、坐标、方块状态和主梯差异。强制结束进程仅模拟应用中断。

### 核对待上传附件

在干净的源码仓库准备好对应提交或暂存全部改动，将两份已测试的 EXE 放在同一构建目录。用 Python 3.11 以上版本，在仓库根目录运行以下命令，第二个路径替换为实际构建目录。

```powershell
python tools/check_release.py ..\svoxel-v1.4.0-win64.zip .\target\release
```

校验工具读取 ZIP 和同目录同名的 `.zip.sha256`，对照仓库的源码、教程资源、两个已测试程序的摘要和版本。发布时请确认目标提交与此处核验的一致，只选本次核验的 ZIP 及其校验附件。可下载后重新运行相同检查。每个版本号只对应一组附件。

### 1.3.1 历史记录

- 优化构建通过生产端 123 项、工作台 48 项测试。工作台含 6 项外部样例测试。两端 Clippy 均按警告即失败运行。
- 回放 16 栋建筑，共 112,526 个非空气格。独立解析每栋投影与工作台副本，坐标、方块状态与基线一致。8 份中断恢复后另存的建筑均通过文件对验证，每份 10,456 格。
- 两份 1.3.0 工作台与当时的 1.3.1 交叉访问，共 16 次全部拒绝，内容摘要不变。相同格式但程序版本不一致时拒绝访问。缺失或篡改归档引用时停止打开工作区。
- 强制结束预览进程 30 次、快照写入进程 8 次、归档相关进程 12 次。重开并重试后，已发布内容和回执符合预期，未观察到额外的批次、临时文件或无引用快照。
- 12 轮、每轮 16 个进程同时提交，同一轮最多产生 1 个候选。同一请求的重复回执不重复发布。
- 连续 5,000 轮预览、读取和放弃，重开后无候选，正文仍为 2,264 格。本次另有并发和故障测试同时进行，每轮耗时中位 18.91 毫秒，P95 为 91.15 毫秒。156 份分组归档全部可读取。

以上为本机结果。强制终止进程只模拟应用中断，未模拟硬件断电。未做游戏内粘贴验证。

### 1.3.0 历史记录

Windows 11 x64 上的 1.3.0 候选构建通过生产端 123 项、工作台 43 项测试。两端均使用锁定依赖的优化构建，Clippy 按警告即失败运行。工作台总数包含需要外部样例的扩展测试。

| 检查 | 本轮结果 |
| --- | --- |
| 生产端回放 | 16 栋建筑共 112,526 个非空气格，逐栋 `.schem` 摘要与各自基准一致 |
| 局部几何 | 住宅屋面修改 1,078 格，空白亭子新增 804 格，核对候选、保留、撤销、重做和成对重开 |
| 材料 | 9 格横梁导出后均为 `minecraft:oak_log[axis=x]`。拼错材料字段不会发布候选 |
| 同机协作 | 100 轮窗口同步无漏更。8 轮并发，每轮 8 个请求，仅发布 1 个候选 |
| 模组 | 无效声明不占用 ID，同 ID 的修正版可导入。保持 120 个合成包不变，更换额外的一个小包后，首笔预览中位耗时从 100.31 降至 14.59 毫秒 |
| 放弃历史 | 每组 400 轮预览、读取和放弃，工作区文件从 2,009 个降至 101 个。重开会话后可重取相同回执 |

两版对照使用本机旧局部几何构建和本次候选构建。每个合成包有 128 条声明，换包预览 1,024 格，计时 9 次。归档测试含三组共 1,200 轮，普通轮次中位耗时 13.52 毫秒，触发归档的 36 轮中位耗时 73.01 毫秒，最慢一次 363.31 毫秒。数据包含本机进程通信和磁盘操作。不同机器的结果会有差异。

这些检查覆盖文件、原生窗口与同机客户端。未在 Minecraft 或 Axiom 中实机粘贴，未执行第三方模组，也未测试断电或整夜负载。

## 运行验收

在源码根目录运行 `cargo test --release --locked --manifest-path workbench/Cargo.toml` 可直接验证工作台基础功能和随包两层住宅教程。`bundled_house_matches_both_quick_start_examples` 检查手动清单和协作候选修改同一格玻璃。以下扩展验收依赖外部样本，常规使用无需准备。

只在**全新的测试目录**运行。脚本会用自动复核意见完成测试任务，不应用于真实委托。示例使用 PowerShell 7、Python 3.9+、Windows x64 MSVC、Rust stable 和 Windows SDK。请将开头的路径指向本机测试资料。`$template` 需要包含 `manifest.json` 和 `逐栋资料`。开发交接包只有导出后的样例，不能替代原工程。

```powershell
$kit = 'D:\SVoxelQA\v03'
$template = 'D:\SVoxelQA\关都建筑模板_16件_SVoxel_v1.2.0'
$base = 'D:\SVoxelQA\基线0363562\SVoxel.exe'
$dev = 'D:\SVoxelQA\实施前开发版\SVoxel.exe'
$py = (Get-Command python.exe).Source
$lab = (New-Item -ItemType Directory -Path D:\SVoxelQA\M2-test).FullName
$env:CARGO_TARGET_DIR = Join-Path $lab 'build'
$prod = Join-Path $env:CARGO_TARGET_DIR 'release\svoxel.exe'
$wb = Join-Path $env:CARGO_TARGET_DIR 'release\SVoxelWB.exe'
$qa = 'workbench/qa'

cargo test --release --locked
cargo build --release --locked
cargo build --release --locked --manifest-path workbench/Cargo.toml
cargo clippy --release --locked --all-targets -- -D warnings
cargo clippy --release --locked --all-targets --manifest-path workbench/Cargo.toml -- -D warnings
& $py -B -X utf8 "$qa/replay.py" $base $template "$lab/base"
& $py -B -X utf8 "$qa/replay.py" $dev $template "$lab/dev" --compare "$lab/base"
& $py -B -X utf8 "$qa/replay.py" $prod $template "$lab/new" --paired --compare "$lab/base"
& $py -B -X utf8 "$qa/compat.py" $prod "$lab/checks" "$lab/base" "$lab/dev"

& $py -B -X utf8 "$qa/fault_copy.py" "$lab/fault"
cargo build --release --locked --manifest-path "$lab/fault/Cargo.toml" --target-dir "$lab/fault-target"
& $py -B -X utf8 "$qa/projects.py" $prod "$lab/demo" --fault-exe "$lab/fault-target/release/svoxel.exe"

$alone = (New-Item -ItemType Directory -Path "$lab/alone").FullName
Copy-Item -LiteralPath $wb -Destination "$alone/SVoxelWB.exe"
& $py -B -X utf8 "$qa/check_pairs.py" "$alone/SVoxelWB.exe" $kit "$lab/new" "$lab/demo"
$env:SVOXEL_KIT = $kit
$env:SVOXEL_HOUSE = (Get-ChildItem -LiteralPath "$lab/demo/建筑库" -Directory -Filter '一期*' | ForEach-Object {Join-Path $_.FullName 'workbench'})
$env:SVOXEL_SHOTS = "$lab/shots"
$env:SVOXEL_M2_RESULTS = "$lab/edited"
cargo test --release --locked --manifest-path workbench/Cargo.toml -- --include-ignored
& "$qa/desktop.ps1" "$alone/SVoxelWB.exe" "$kit/gallery16/07" "$lab/ui-first-json" -JsonFirst
& "$qa/desktop.ps1" "$alone/SVoxelWB.exe" $env:SVOXEL_HOUSE "$lab/ui-first-schem"
$both = (New-Item -ItemType Directory -Path "$lab/both").FullName
Copy-Item -LiteralPath $prod -Destination "$both/SVoxel.exe"
Copy-Item -LiteralPath $wb -Destination "$both/SVoxelWB.exe"
& "$qa/desktop.ps1" "$both/SVoxelWB.exe" $env:SVOXEL_HOUSE "$lab/ui-both" -Python $py -Templates $template

$case = "$kit/cases/celadon"
$ui = "$lab/stair"
& "$qa/desktop.ps1" "$alone/SVoxelWB.exe" "$kit/pairs/unassigned" $ui -CeladonPatch "$case/patch.json"
foreach ($item in 'candidate','undo','redo') {
    & $py -B -X utf8 "$kit/pairs/verify_pairs.py" --check "$ui/$item/building.schem" "$ui/$item/building.regions.json"
}
& $py -B -X utf8 "$case/verify.py" --candidate "$ui/candidate/building.schem" --restored "$ui/undo/building.schem"
& $py -B -X utf8 "$case/verify.py" --candidate "$ui/redo/building.schem" --restored "$ui/undo/building.schem"
```

- `replay.py` 逐栋创建独立项目，重新获取任务号、图号和稿号，核对输入、返回码、正式文件、归档摘要、尺寸、原点、预览和分区。它复现留存的调用顺序。原外部调度脚本须单独验收。
- `compat.py` 在旧任务副本执行新程序的 `--verify`，比较操作前后所有文件摘要。另用 `06_parametric_eave.json` 检查实例、两张显式构面和两种进深。
- `fault_copy.py` 会同时复制根构建脚本及 `build_icon.rs`，只给临时副本加入故障。它在第一份文件成功后占用第二份文件的目标路径。`projects.py` 验证错误稿、失败回滚、重试、命名和默认目录隔离，并验证只改用途的两个建筑具有相同的正式投影。故障副本不可分发。
- `check_pairs.py` 捕获独立 EXE 的标准输出和退出码，核对 19 对参考文件、异常输入及新归档。剥离新增的 Metadata 后比较全部 NBT 字节，包括调色板和方块数据。
- `desktop.ps1` 启动隔离的原生应用，仅向测试进程所属窗口发送消息，操作两个文件对话框并记录窗口截图。并行模式要求安装目录仅有两个 EXE，在查看期间复跑 16 栋，核对前后画面。Rust 图形测试额外验收切片、拾取、快速改选和旧结果失效。
- `-CeladonPatch` 在实际窗口中预览并放弃单格，批量填充并撤销，再限制主梯区、导入清单、逐次另存保留稿、撤销稿和重做稿。与 `-Python $py -Templates $template` 合用时，请另建仅含两个 EXE 的安装目录，脚本会在预览期间运行模板批次并核对画面。
- 单元测试覆盖第 79 格越界、空气保护、重复坐标、前值冲突、负坐标与跨区块可见面、等数量平移后的 Offset、分区轮廓、历史分支和另存目标冲突。交接包通路脚本只按该样例的通行定义测量，不模拟游戏物理。

工作台测试还会对两层住宅西窗 `[0,2,11]` 执行加玻璃、放弃、保留、确认、撤销、重做和删玻璃，用实际体素和另存后的洞口占用表交叉核对。生产端单测包含摘要齐全但洞口记录过时的旧稿。共享测试覆盖新旧历史切换、请求号重放、文件超限及发布失败时清理本笔临时数据。双进程脚本要求并发竞争后只增加获胜候选的批次文件。

## M3 同机双进程

在 Windows x64 交互桌面运行下列命令。脚本启动测试窗口与独立请求子进程，使用原生窗口消息操作测试进程的按钮。进程中断测试仅终止脚本本次创建的临时工作台子进程。请给每次验收分配新的目录。

```powershell
& $py -B -X utf8 "$qa/sync.py" $wb $kit "$lab/m3" --count 100 --production $prod --templates $template
```

先验证主梯锁区、越界拒绝、候选读写、授权限制、人工放弃与保留错稿保护、两次撤销及重做。用交接包原脚本逐格检查四份输出。在候选显示期间重放 16 栋，核对截图。随后测试同时提交、进程中断恢复、阻塞期间跳号及人工抢先改动。窗口启动参数 `--trace` 在该工作区记录首帧。100 次分别启动独立请求进程，每一次等待 AI 候选首帧和放弃后的还原帧。以同机系统时钟计算索引原子改名完成至窗口完成绘制的时间。`timings.json` 保存每次时间戳，`report.json` 汇总中位数、顺序统计 P95、最大值及漏更。该测量不包含物理显示器刷新或模型推理。

## M4 接入与心跳

用同一套 Windows 环境和独立测试目录。持续会话测试需要源码中的 `workbench/svx_client.py`，全程只操作交接包建筑的副本。

```powershell
& $py -B -X utf8 "$qa/live.py" $wb $kit "$lab/m4-live"
```

检查工作区编号、首个应答、重复连接、主动断开、心跳超时、进程异常退出、复核与撤销。`live.json` 记录断线时间与修改数量。请人工对照输出中的状态栏截图。M3 同机双进程测试仍比较模型、候选和锁区等画面，排除动态刷新的接入状态行。

另有**需单独同意**的剪贴板测试。它会将接入指令留在系统剪贴板中，替换原内容。在可写的测试程序目录中保留新建的玉虹大厦协作工作区。请仅在用户明确允许时运行，且把 `$wb` 指向将要实际使用的工作台路径。

```powershell
& $py -B -X utf8 "$qa/clipboard.py" $wb $kit "$lab/m4-paste" --replace-clipboard
```

它点击工作台复制按钮，将本次复制的内容粘贴进原生文本框，核对路径、编号和只读验证结果。它不会执行剪贴板中的文本。

## 工作台模组导入

```powershell
& $py -B -X utf8 "$qa/mods.py" $wb "$lab/mods"
```

请指定新的空路径。在独立目录复制待测工作台，使用仓库的两层住宅和脚本临时构造的方块状态与纯色贴图，不需要安装模组。测试会自动操作该测试窗口的文件选择器和确认框，无需剪贴板。核对单选与多选导入、同名文件、冲突 ID、损坏包、无方块包、手动放入后的自动发现、运行中替换与移出，以及同一 AI 会话和工作台中的预览、保留、放弃和撤销重做。结果记录在 `result.json` 和窗口截图中。测试不运行游戏或模组代码。

## 局部几何与模组同步

```powershell
& $py -B -X utf8 "$qa/geometry.py" $wb "$lab/geometry"
& $py -B -X utf8 "$qa/refresh.py" $wb "$lab/refresh"
```

两项均在新的独立目录运行。`geometry.py` 以持续会话提交屋顶与亭子，核对未授权提交、候选、窗口保留、撤销、重做、导出及成对重开。`refresh.py` 对照同一会话和新进程，测试目录无效、包数超限、等长同时间戳替换、独占后释放以及原版和模组构件。仅使用临时生成的资源，不依赖游戏或外部模组。
