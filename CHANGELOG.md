# SVoxel 版本与发布记录

[项目首页](README.md) · [GitHub Releases](https://github.com/startrrrrrrr/SVoxel/releases) · [提交记录](https://github.com/startrrrrrrr/SVoxel/commits/main/) · [许可协议](LICENSE)

本页从独立架构的 1.0.0 起记录迭代。软件版本、许可版本和文档修订分别记录。早期实验另见[来源说明](PROVENANCE.md)。对保留的历史包列出文件摘要，只有已在 GitHub 发布的记录附带发行页链接。

## 2026-12-30 · 1.2.0 建筑展示更新

- [建筑展示](docs/gallery.md)选入磁浮列车站、高层办公楼和八角场馆。每件提供原版方块投影、轴测预览、六图对照和[文件校验值](docs/data/buildings.csv)。
- 保留此前七份下载，住宅白模和两份道场用于对照。此次仅更新仓库展示资料，程序、实测评分、发行标签和下载包均未变。

## 2026-12-30 · 1.2.0 许可与文档修订 1

**Source Available · Free for Non-Commercial Use**

- 正式采用 [SVoxel 非商业共享许可协议 v1.0](LICENSE)。禁止将软件和生成成果用于变现。分发修改版二进制文件时须同时免费提供完整对应源码。分享可复用作品须传达非商业条件。使用前请阅读第五、六条的交付要求、第八条的责任限制和第九条的终止后果。
- 增加中英文简介、[使用与构建指南](GUIDE.md)、[七件建筑的预览与投影](https://github.com/startrrrrrrr/SVoxel/blob/b84e4b5d08d249c070a68c3ba8fe6d1225ce3191/docs/gallery.md)、[几何架构与反馈示例](docs/architecture.md)和[模型实测报告](docs/model-evaluation.md)。
- 此次未更改程序逻辑、内嵌说明、几何协议或导出格式。软件继续标识为 1.2.0。许可适用于本次明确随附协议的自有材料，不追溯变更既有许可。原 `v1.2.0` 标签、附件及其源码快照保持原样。获取附本协议的源码时，请选择包含本修订的提交。

## 2026-12-30 · 1.2.0

[发行页与原始附件](https://github.com/startrrrrrrr/SVoxel/releases/tag/v1.2.0) · [源码 fe08afb](https://github.com/startrrrrrrr/SVoxel/tree/fe08afb4ffd6f23f83c76d0e82abae6a8d8ccd1b) · [相对 1.1.0 的变更](https://github.com/startrrrrrrr/SVoxel/compare/402078d7d10a91cfb7cfa8883e83b668adf83644...fe08afb4ffd6f23f83c76d0e82abae6a8d8ccd1b)

- 引入 Minecraft Java 1.21.1 的 1,060 个原版方块 ID。从本机 `mods/` 按需读取模组 JAR 的客户端资源。支持按完整 ID 和属性查询、选材、统计与复核。
- 从九步构思扩展到十步。普通任务加入查库和材料设计，明确的白模任务可以跳过选材。预览采用代表色，投影保存方块状态。
- 引入 `--project`，多个建筑可以共用程序和模组目录。按项目隔离工作区，在最终批准后生成独立的建筑清单、投影、预览及审计副本，按需保留测量信息。
- 记录独立架构的来源、第三方依赖、资料边界与历史致谢。

**从 1.1.0 迁移**　旧的单任务调用保留。新项目可复用一个可写安装目录。命名后每次命令都要沿用该项目名，任务号与图号仍由当前项目生成。不要用新程序覆盖已交付任务的工作快照。

## 2026-12-30 · 1.1.0

[源码 402078d](https://github.com/startrrrrrrr/SVoxel/tree/402078d7d10a91cfb7cfa8883e83b668adf83644) · [自 1.0.0 起的代码变更](https://github.com/startrrrrrrr/SVoxel/compare/05e7ec4e5d40449525a651a3e584a12ccb7852a8...402078d7d10a91cfb7cfa8883e83b668adf83644)

- 以统一设计提交点、曲线、楼层、功能边界、楼板、开口及显式曲面。增加参数化求值、共享曲边、平面、直纹面、旋转面及 Coons 曲面。
- 引入图纸登记、稿件关联和复核流程。线框任务批准一次，结构任务先复核线框，再复核实体。
- 加入按需几何测量、投影重叠、通行计算、前后稿对照及交付回读。

**从早期线框版本迁移**　新任务需要先初始化和交图。旧线框按显式 `svoxel.frame.v1` 流程提交。不要将早期拖入文件直接交付的操作与新流程混用。

## 2026-12-28 · 1.0.1

保留的 Windows 包只做建筑主体线框。增加边的结构用途与合并格点检查，输出预览、审计和线框投影，支持打包示例及独立输入。当前独立提交历史没有单独对应的源码快照。本条依据归档包内的使用说明整理。后续以 1.0.1 编号开展的实验包含开发中的实体流程，和该包的功能范围有差异。

## 2026-12-28 · 1.0.0

[独立架构起点 05e7ec4](https://github.com/startrrrrrrr/SVoxel/tree/05e7ec4e5d40449525a651a3e584a12ccb7852a8)

采用 `svoxel.curves.v1`，从三维点与有向曲线生成线框。支持指定连接、闭合及相切关系，输出轴测预览、审计记录和 Sponge v3 线框文件。这个版本没有墙、楼板和屋面的实体填充。

## 历史 Windows 包核对表

下表中的 1.0.0、1.0.1、1.1.0 是留存包的记录。1.2.0 原始 ZIP 同时与 GitHub 附件核对过长度和摘要。表中日期使用项目记录或留存包日期。旧包不因列在本表中自动采用新许可。

| 原始 ZIP | 字节 | SHA-256 |
| --- | ---: | --- |
| `svoxel-v1.0.0-win64.zip` | 322,390 | `300da6afdc071191bb85002f94812ff1eba8eea6e2afac6656ae82350cdec1e7` |
| `svoxel-v1.0.1-win64.zip` | 401,982 | `cd55ea286af5ec67cbd827d7b6280a3ea776720c0845a8f8db80aec1918ccbf7` |
| `svoxel-v1.1.0-win64.zip` | 826,238 | `cae1c204dfa4f2fe384d508238c13bdbf5c2fbeca77382806c2a65cf3a1d84cd` |
| `svoxel-v1.2.0-win64.zip` | 1,005,087 | `c53b4e19e35dfea1a3215fbb6658419cd4bd680ceded7afc81a0415461b4d100` |

在文件所在目录运行 `Get-FileHash -Algorithm SHA256 .\svoxel-v1.2.0-win64.zip`，将结果与对应行比较。摘要只针对同名原始文件，重新压缩会改变结果。

后续发布请在此页顶部新建一节，记录日期、版本、源码提交、可用的发行链接、变更和迁移事项，并为原始附件留存摘要。补发文档或替换构建时分别记录修订，不移动历史标签。
