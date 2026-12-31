# SVoxel 源码与资源来源说明

## 1.3.0 新增材料

本次新增工作台、协作客户端、单格修订和配套说明。随包的[可编辑示例](examples/workbench/)来自仓库的[两层住宅设计](examples/space_house.json)，沿用原样例的点、楼板、边界和用途。它由 1.3.0 的隔离演示任务导出，只用于学习文件配对与方块修改。[分区截图](docs/images/workbench.png)来自 Windows 原生工作台载入这组文件后的实际画面。

[屋面替换](examples/workbench/roof.geometry.json)与[空白亭子](examples/workbench/pavilion.geometry.json)是可直接导入工作台的局部几何样例。屋面样例按上述住宅的模型坐标和旧材料编写。两份构件均使用原版方块。

源代码包含验收脚本。外部交接包、模板批次、用户委托、测试工作区和模组 JAR 不随本次分发。生产端和工作台使用的 Windows 依赖列在[第三方声明](THIRD_PARTY_NOTICES.txt)中。下方的历史比对范围保持原样，不延伸至未参与该次比对的新文件。

## 历史比对结论与适用范围

本次比对覆盖 SVoxel 1.0.0 重构、1.1.0 以及 1.2.0 发布候选内容。当时未发现所比对的构建引入 Ouranix 引擎、前端、MCP 或旧模组资源的证据。比对可识别相同文件和部分连续片段，无法排除改写、翻译、拆分或未留存的来源，也无法单独确定作品的法律性质。

### 历史边界

| 范围 | 依据 |
| --- | --- |
| 早期项目 | [Ouranix v1.8.8](https://github.com/ChthollySeniorious1105/ouranix/tree/v1.8.8) 与早期实验分支，至 `a1e16f0`，共 204 次提交 |
| 独立开发历史 | 从 `05e7ec4` 的 1.0.0 重构开始，随后为 `402078d` 的 1.1.0。两份源码快照均保留原作者、日期及文件树 |
| 本次对照 | 1.2.0 增补来源说明前的 75 个文件，其中 Rust 源文件 46 个，包含测试和构建脚本 |

旧线和新线的文件按 Git 内容标识去重。新线三份快照共 132 份不同内容，和旧线 4,294 份不同内容没有整文件相同的记录。比较范围包括历史上已经移出的样例与生成文件。

### 代码和数据

- 对比新架构 77 份与旧线 1,715 份不同版本的 Rust 文件。忽略空白和注释后按词法片段抽查，并额外对普通标识符做统一替换后比较。长片段筛查未发现匹配。缩短窗口后，逐项复核的相同片段集中在 Gzip 写入、格式化方块属性、XML 转义和常规导入。命中片段本身不足以推断具体来源。
- 去空白后的连续行匹配集中在 Cargo 自动生成的依赖锁、第三方许可文本和一处历史 JSON Schema 的通用字段。对 JSON 排序并展开后，未发现连续六条有效行相同的样例或数据片段。
- [导出器](src/export.rs)按 [Sponge Schematic v3](https://github.com/SpongePowered/Schematic-Specification/blob/master/versions/schematic-3.md) 写入调色板、偏移和方块数据。SVoxel 从最终格点表生成投影。旧版 Ouranix 使用世界区域和另一套 NBT 写入流程。共享格式和压缩库分别记录在格式文档和依赖清单中。
- [原版方块表](data/README.md)由 Minecraft Java 1.21.1 数据生成器报告提取。注册名、属性、候选值和默认值均能从报告复原。原版数据和商标的权利归各自权利人。使用时请查阅 [Minecraft EULA](https://www.minecraft.net/en-us/eula) 与[使用指南](https://www.minecraft.net/en-us/usage-guidelines)。随附内容不含游戏程序、原版贴图或用户模组 JAR。
- [曲面示例](examples/surfaces/)中编号 01 至 04 的点和曲线来自 SVoxel 项目的 `SVoxel_Surface_Handoff` 交接包。项目负责人确认，包内计算资料由其使用另一款 AI 为 SVoxel 专门制作，来源独立于 Ouranix。团队将四个样例适配到统一建筑协议。包内还收录了三份与 1.0.0 一致的早期线框样例。交接包的 Python 和 C++ 实验程序、实验数据集与图片未随版本分发。
- Rust 第三方依赖及对应许可见 [Cargo.lock](Cargo.lock) 和 [Windows x64 第三方声明](THIRD_PARTY_NOTICES.txt)。第三方许可仅适用于相应组件。

## 许可边界

Ouranix v1.8.8 的核心引擎与 Studio 采用 [AGPL-3.0-or-later](https://github.com/ChthollySeniorious1105/ouranix/blob/v1.8.8/LICENSE)。项目提供的[额外许可](https://github.com/ChthollySeniorious1105/ouranix/blob/v1.8.8/LICENSE-EXCEPTIONS.md)分别涉及用户生成内容及列明的评测工具。两项例外均未豁免引擎代码。涉及复制或改编时，应按实际涉及的材料和[许可证正文](https://spdx.org/licenses/AGPL-3.0-or-later.html)判断义务。更名、变更提交历史或致谢均不能替代对原许可的履行。

**Source Available · Free for Non-Commercial Use**

自 2026 年 12 月 30 日正式引入 [SVoxel 非商业共享许可协议 v1.0](LICENSE) 的提交起，明确随附该协议的 SVoxel 自有材料按其授权。旧标签、既有附件及第三方材料保留各自原有的授权状态。详情见[版本记录](CHANGELOG.md)。

## 建筑展示与实测资料

[建筑展示](docs/gallery.md)的单幅轴测预览由 SVoxel 直接输出。三组补充视图来自项目方提供的 `关都建筑模板_16件_SVoxel_v1.2.0.zip`，按实际方块绘制。原包的 SHA-256 为 `964981b85041b3d462ed855f6e46f2505d901369b4e6d9bfde28bd967191f115`。

| 原包编号与名称 | 展示名称 | 文件名主体 |
| --- | --- | --- |
| 01 西尔佛公司 | 高层办公楼 | `tower` |
| 02 磁浮列车站（含列车与站台） | 磁浮列车站 | `station` |
| 04 金黄道馆 | 八角场馆 | `octagon` |

每件选用原包中的建筑投影、原生效果图和实际投影与轴测图，分别对应 `docs/models/*.schem`、`docs/images/*.png` 和 `docs/images/*-views.png`。仅调整文件名和存放位置。原包记录的生成版本为 [SVoxel 1.2.0](https://github.com/startrrrrrrr/SVoxel/tree/b84e4b5d08d249c070a68c3ba8fe6d1225ce3191)。[样例分享说明](docs/models/README.md)仅涉及项目方有权许可的内容。原始名称用于核对来源，第三方名称与参考资料的权利归各自权利人。

展示记录中的方块名称用于说明设计选材。未随附委托参考图、游戏贴图或模组文件。[模型测试数据](docs/model-evaluation.md)从本项目历史实验记录整理，仅保留用于核对结论的字段，不包含本地工作路径或账户凭据。

新增外部源码、样例或资源时，请同时记录来源、对应版本、涉及的文件和可适用的授权依据。若发现早期材料仍有实质沿用，请保留原始声明并重新核对其分发条件。
