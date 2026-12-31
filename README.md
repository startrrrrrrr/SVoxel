# SVoxel 1.4.0

**Source Available · Free for Non-Commercial Use**

**1.4.0 · 稳定生产与 AI 协作 / Stable Production & AI Collaboration**　[更新与迁移](CHANGELOG.md) · [Windows 验收](workbench/qa/README.md)

**共享工作区升级**　1.4.0 仅打开由 1.4.0 创建的 `svoxel.workspace.v4` 工作区。旧测试构建即使同为 v4，也要迁移。请先备份完整工作区，在原版工作台复核待审候选，使用“成对另存”保存同一稿的 `.schem` 和 `.regions.json`。将新版解压到新的可写目录，用这两个文件新建工作区。旧锁区、授权、待审候选与撤销历史留在原目录。请重新设置保护区和授权，重新复制 AI 接入指令，确保命令端与窗口使用同一套程序。

**Upgrading to 1.4.0.** Back up your old workspace. In its original workbench, review pending changes and save the matching `.schem` and `.regions.json` files together. Open the pair in a fresh 1.4.0 workspace, including when moving from an earlier v4 test build. Locks, permissions, pending proposals and undo history stay in the old workspace. Recreate protections and copy new AI connection instructions.

[下载 / Releases](https://github.com/startrrrrrrr/SVoxel/releases) · [快速开始 / Guide](GUIDE.md) · [3D 工作台 / Workbench](workbench/README.md) · [建筑展示 / Gallery](docs/gallery.md) · [几何架构](docs/architecture.md) · [模型实测](docs/model-evaluation.md) · [版本记录](CHANGELOG.md) · [License](LICENSE)

**用自然语言描述你想建的房子，让 AI 设计，让 SVoxel 计算。** 你可以先说“做一座临水茶室，檐角微翘，坐在廊下能看到水面”。外部 AI 把这个想法画成方案，选好材料，再用点、曲线和曲面描述建筑。SVoxel 计算它们实际落在哪里，生成预览和可导入 Minecraft 的 `.schem`。你可以看着线框改屋顶，不必逐格编写放置指令。

**SVoxel helps you design Minecraft buildings with an external AI assistant.** Start with a brief in your own words. Your assistant proposes a layout, draws a plan and selects materials. SVoxel turns the geometry into blocks, measures the result and exports a Sponge v3 schematic. You decide which design to keep. The program runs locally and includes no AI model. On Windows, the 3D workbench lets you inspect floor plans, lock areas and preview changes ranging from a single block to a curved roof. You can also start in an empty workspace.

| 磁浮列车站 · Maglev station | 江南临水茶室 · Teahouse | 八角场馆 · Octagonal hall |
| :---: | :---: | :---: |
| [![蓝色拱顶下的站台与白色列车](docs/images/station.png)](docs/images/station-views.png) | [![深色起翘屋面和临水木平台](docs/images/teahouse.png)](docs/gallery.md) | [![金色退台屋面和菱形天窗](docs/images/octagon.png)](docs/images/octagon-views.png) |
| [47 × 22 × 36 · .schem](docs/models/station.schem) | [33 × 20 × 25 · .schem](docs/models/teahouse.schem) | [37 × 16 × 33 · .schem](docs/models/octagon.schem) |

尺寸为宽 × 高 × 深，单位为格。车站和场馆来自 1.2.0，茶室来自 1.2.0-dev。点击车站或场馆预览可看六图对照，也可以查看 [11 层办公楼](docs/images/tower-views.png)和[全部 10 份建筑投影](docs/gallery.md)。

## 设计理念 · Design philosophy

**把设计选择留给人和 AI，把可测量的部分交给程序。** 例如设计图要求屋檐挑出两格，程序可以报告实际挑出 1.5 格、覆盖整面墙宽。你可以让 AI 调整檐线，也可以保留这个比例。程序不会替你把屋顶改成固定样式。

**One design, two kinds of evidence.** Ask how far an eave projects from a wall, then check which blocks actually occupy a doorway. The first question uses the design geometry. The second uses the voxel grid. Reviewing both lets you catch a blocked opening even when the drawing looks right.

| 设计者和外部 AI | SVoxel | 复核时看什么 |
| --- | --- | --- |
| 比选方案，画平面、剖面和主要立面 | 记录规划图与稿件的对应关系 | 入口、楼层和动线是否符合委托 |
| 定义点、曲线、空间分界和曲面 | 生成线框，测量跨度、夹角、覆盖与改稿差异 | 屋檐、屋脊和支撑是否对齐 |
| 选择原版或模组材料，决定如何修改 | 填充结构，统计实际方块，按给定条件计算可达性 | 洞口有没有被占用，路线能否走通 |
| 在复核意见中指定单个错格 | 查询该格和六个邻格，按坐标修订并生成新预览 | [单格修订](使用说明.md)是否只影响预期位置 |
| 审阅并批准当前稿 | 导出投影，回读后按建筑归档 | 预览、方块和交付清单是否对应同一稿 |
| 在工作台框选范围，人工修改或让 AI 提交候选 | 检查锁区、版本与方块前值，显示增删和替换 | 只保留满意的方案，另存新的建筑与分区文件对 |

## 开始使用 · Getting started

> **使用前请阅读[非商业共享许可协议 v1.0](LICENSE)。** 禁止通过软件或生成成果变现。分发修改版 EXE 必须同时免费提供该版本完整对应源码。请特别留意第五、六条的分享条件、第八条的责任限制和第九条的终止后果。
>
> **Non-commercial use only.** Do not monetize the software or its generated buildings. If you distribute a modified binary, provide its complete corresponding source at the same time, free of charge. See sections 5–6 and 8–9 of the [Chinese license](LICENSE) for sharing, liability and termination terms.

Windows x64 · Minecraft Java 1.21.1 · Sponge Schematic v3

在 [Releases](https://github.com/startrrrrrrr/SVoxel/releases) 下载 `svoxel-v1.4.0-win64.zip` 和同名 `.sha256` 文件，按[指南](GUIDE.md)校验后完整解压到新的可写目录。压缩包同时包含生产端、工作台、示例、许可和对应源码。GitHub 自动生成的 Source code 压缩包需要[自行编译](GUIDE.md#从源码编译)。

| 你想做什么 | 打开哪个程序 | 从哪里开始 |
| --- | --- | --- |
| 直接看模型、切片、修改方块 | `SVoxelWB.exe` | 载入 [两层住宅文件对](examples/workbench/)，按[第一次编辑](workbench/README.md)试装一格玻璃 |
| 从空白建亭子，或给住宅换屋顶 | `SVoxelWB.exe` | 用[局部几何样例](workbench/README.md#局部几何)预览实际增删范围，再决定是否保留 |
| 让 AI 从需求生成新建筑 | `SVoxel.exe` | 把下方委托交给能操作本机文件、执行命令和查看图片的 AI |
| 让 AI 协助修改已交付的建筑 | `SVoxelWB.exe` | 载入工作台文件对，点击“复制 AI 接入指令”，把整段文字粘贴给 AI |

**Quick start.** Extract the Windows ZIP into a writable directory. Run the command below in PowerShell to inspect the included house. To start a new design, ask a local AI assistant to run `.\SVoxel.exe --project Teahouse --start`. Keep the same project name throughout. The built-in guide is in Chinese.

### 先试工作台 · Try the workbench

在解压目录的 PowerShell 中运行，或双击 `SVoxelWB.exe` 手动选择下面两个文件。

```powershell
.\SVoxelWB.exe --open .\examples\workbench\building.schem .\examples\workbench\building.regions.json
```

![SVoxel 1.3.0 Windows 工作台中的两层住宅与功能分区](docs/images/workbench.png)

**编辑已有建筑**　将同一稿的 `building.schem` 与 `building.regions.json` 一起载入。展示页上的单独投影和线框稿缺少配对信息。试着导入 [屋面构件](examples/workbench/roof.geometry.json)，对照 538 格新增、220 格删除和 320 格替换，再决定是否保留。

**从空白起建**　选择“协作工作区 → 新建空白工作区”，再选“共享工作区 → 导入局部几何并预览”，打开 [亭子构件](examples/workbench/pavilion.geometry.json)。预览应新增 804 格。保留后用 Ctrl+S 成对另存。要继续协作，请保留完整工作区。

**模组材料**　通过底栏的[导入 MOD](workbench/README.md#打开工作台后添加模组)选择 JAR，或放入程序同级的 `mods/`。工作台自动刷新，遇到无效声明时会列出方块 ID。程序读取静态资源，游戏端仍需安装对应模组。

**Try local geometry.** Import `roof.geometry.json` into the original sample house or `pavilion.geometry.json` into a new blank workspace. Review the block changes before accepting. Keep the entire workspace to retain locks and history. For modded blocks, place JARs in `mods/` beside the executable and install the matching mods in Minecraft.

初次接入默认为**仅预览**。核对工作区编号和最近访问时间，再请 AI 提交修改。短命令显示“单次已验证”。支持[持续会话](workbench/协作协议.md)的客户端自动回应心跳。即使断开，待复核候选仍可由你保留或放弃，区域授权需主动撤回。

### 再建一栋 · Start a project

> 用 SVoxel 设计一座江南临水茶室。让我能从廊下望见水面。先运行 `.\SVoxel.exe --project 临水茶室 --start`，按返回的流程画图、选材、建模。检查挑檐距离和从入口到前廊的通路，再交付投影、预览和工作台文件对。

命名任务的原件在 `workspace/项目名/output/`。实体最终批准后，到 `建筑库/项目名__任务号/workbench/` 找到可精修的副本。其他工具可按 [建筑归档协议](建筑归档.md) 读取同级清单。共享归档前请检查委托文字和图纸。

**当前范围**　程序专注于线框和建筑结构。墙体开口默认留空，玻璃和门扇需要设计者另行表达。程序不会自动布置家具、照明，也不替你鉴定建筑质量。请先在存档副本中试贴。

## 继续阅读 · Documentation

- [使用说明](使用说明.md)和[完整命令指南](GUIDE.md)覆盖规划图、选材、统一设计、复核与构建。
- [点、线、面怎样变成方块](docs/architecture.md)沿屋檐示例解释[几何测量](几何测量.md)和实际占格。
- [模型实测](docs/model-evaluation.md)对照流程交付、委托验收和同一道场的两种实现。
- [工作台验收](workbench/qa/README.md#回归结果)记录本次测试的覆盖范围、结果和限制。
- [版本记录与附件校验](CHANGELOG.md)记录 1.0.0 至 1.4.0 的演进与迁移建议。

## 开发与致谢 · Credits

[@startrrrrrrr](https://github.com/startrrrrrrr) 和 [@julianashford647-lan](https://github.com/julianashford647-lan) 共同开发 SVoxel。贡献改动时请说明来源、许可和对已有设计的影响，参见[协议第七条](LICENSE)。

团队早期基于 [Ouranix](https://github.com/ChthollySeniorious1105/ouranix) 探索 AI 辅助建筑设计。感谢其作者和贡献者在建筑生成、预览和导出方面的工作。本仓库从 SVoxel 1.0.0 的点与曲线重构开始记录，当前构建不依赖 Ouranix 引擎、Studio 或 MCP 服务。[来源说明](PROVENANCE.md) · [方块数据](data/README.md) · [第三方声明](THIRD_PARTY_NOTICES.txt)

SVoxel 是非官方的 Minecraft 兼容工具，与 Mojang 或 Microsoft 无关联。SVoxel is an unofficial project, neither approved by nor associated with Mojang or Microsoft.
