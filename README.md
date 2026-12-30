# SVoxel 1.2.0

**Source Available · Free for Non-Commercial Use**

[建筑展示 / Gallery](docs/gallery.md) · [快速开始 / Guide](GUIDE.md) · [几何架构](docs/architecture.md) · [模型实测](docs/model-evaluation.md) · [版本记录](CHANGELOG.md) · [License](LICENSE)

**用自然语言描述你想建的房子，让 AI 设计，让 SVoxel 计算。** 你可以先说“做一座临水茶室，檐角微翘，坐在廊下能看到水面”。外部 AI 把这个想法画成方案，选好材料，再用点、曲线和曲面描述建筑。SVoxel 计算它们实际落在哪里，生成预览和可导入 Minecraft 的 `.schem`。你可以看着线框改屋顶，不必逐格编写放置指令。

**SVoxel helps you design Minecraft buildings with an external AI assistant.** Start with a brief in your own words. Your assistant proposes a layout, draws a plan and selects materials. SVoxel turns the geometry into blocks, measures the result and exports a Sponge v3 schematic. You decide which design to keep. The program runs locally and includes no AI model.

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
| 审阅并批准当前稿 | 导出投影，回读后按建筑归档 | 预览、方块和交付清单是否对应同一稿 |

## 开始使用 · Getting started

> **使用前请阅读[非商业共享许可协议 v1.0](LICENSE)。** 禁止通过软件或生成成果变现。分发修改版 EXE 必须同时免费提供该版本完整对应源码。请特别留意第五、六条的分享条件、第八条的责任限制和第九条的终止后果。
>
> **Non-commercial use only.** Do not monetize the software or its generated buildings. If you distribute a modified binary, provide its complete corresponding source at the same time, free of charge. See sections 5–6 and 8–9 of the [Chinese license](LICENSE) for sharing, liability and termination terms.

Windows x64 · Minecraft Java 1.21.1 · Sponge Schematic v3

1. 从 [Releases](https://github.com/startrrrrrrr/SVoxel/releases) 获取 Windows 包，完整解压到可写目录。也可以按[构建指南](GUIDE.md)从当前源码编译。各版本的许可与附件范围见[版本记录](CHANGELOG.md)。
2. 如需模组材料，把你有权使用的 JAR 放入程序旁的 `mods/`。目标游戏也需支持相应方块。只用原版可直接开始。
3. 把下面的委托交给能读写本地文件、执行命令和查看图片的 AI，或在程序目录运行初始化命令并按提示设计。

> 用 SVoxel 设计一座江南临水茶室。让我能从廊下望见水面。先运行 `.\SVoxel.exe --project 临水茶室 --start`，按返回的流程画图、选材、建模。检查挑檐距离和从入口到前廊的通路，再交付投影和预览。

From the extracted directory, run the following command or ask your local AI assistant to run it. Keep the same project name for every step. The built-in design guide is in Chinese.

```powershell
.\SVoxel.exe --project Teahouse --start
```

命名任务保存在 `workspace/项目名/`，最终文件在其 `output/` 中。其他工具可从 `建筑库/项目名__任务号/manifest.json` 读取[建筑归档](建筑归档.md)。分享原始归档前请检查其中的委托文字和图纸。

**当前范围**　程序专注于线框和建筑结构。墙体开口默认留空，玻璃和门扇需要设计者另行表达。程序不会自动布置家具、照明，也不替你鉴定建筑质量。请先在存档副本中试贴。

## 继续阅读 · Documentation

- [使用说明](使用说明.md)和[完整命令指南](GUIDE.md)覆盖规划图、选材、统一设计、复核与构建。
- [点、线、面怎样变成方块](docs/architecture.md)沿屋檐示例解释[几何测量](几何测量.md)和实际占格。
- [模型实测](docs/model-evaluation.md)对照流程交付、委托验收和同一道场的两种实现。
- [版本记录与附件校验](CHANGELOG.md)记录 1.0.0 至 1.2.0 的演进和本次许可修订。

## 开发与致谢 · Credits

[@startrrrrrrr](https://github.com/startrrrrrrr) 和 [@julianashford647-lan](https://github.com/julianashford647-lan) 共同开发 SVoxel。贡献改动时请说明来源、许可和对已有设计的影响，参见[协议第七条](LICENSE)。

团队早期基于 [Ouranix](https://github.com/ChthollySeniorious1105/ouranix) 探索 AI 辅助建筑设计。感谢其作者和贡献者在建筑生成、预览和导出方面的工作。本仓库从 SVoxel 1.0.0 的点与曲线重构开始记录，当前构建不依赖 Ouranix 引擎、Studio 或 MCP 服务。[来源说明](PROVENANCE.md) · [方块数据](data/README.md) · [第三方声明](THIRD_PARTY_NOTICES.txt)

SVoxel 是非官方的 Minecraft 兼容工具，与 Mojang 或 Microsoft 无关联。SVoxel is an unofficial project, neither approved by nor associated with Mojang or Microsoft.
