# 两层住宅 · 工作台练习

文件来自 [两层住宅设计](../space_house.json) 的 1.3.0 样例导出。只用原版方块。请在解压根目录打开 PowerShell。

```powershell
.\SVoxelWB.exe --open .\examples\workbench\building.schem .\examples\workbench\building.regions.json
```

| 文件 | 用法 |
| --- | --- |
| `building.schem` 和 `building.regions.json` | 同时载入，原稿 2,264 格、2 层、8 个功能区 |
| `window.patch.json` | 在“局部编辑”中手动导入，补一格玻璃 |
| `read.json` | 通过协作接口读取西窗处 `[0, 2, 11]` 的实际方块 |
| `window.preview.json` | 通过协作接口提交同一格修改，等待人工复核 |
| `roof.geometry.json` | 在原住宅的工作区菜单导入局部几何，替换屋顶，预览 1,078 格差异 |
| `pavilion.geometry.json` | 新建空白工作区后导入局部几何，从零建造 804 格亭子 |

请先看[局部几何](../../workbench/README.md#局部几何)。两份构件只含几何和范围，不能作为 `--request` 文件直接执行。通过 AI 预览时，在顶层补上 `op="preview_geometry"`、新 `request_id` 和当前 `base_rev`，使用刚读取的工作区编号。保留原样例用于下一次练习。

以下两条补窗路线任选其一。手动操作见 [工作台教程](../../workbench/README.md)。协作练习请用原样例新建工作区，点击“复制 AI 接入指令”，让 AI 完成只读核对。也可以自行在 PowerShell 中操作。

```powershell
# 填写刚才复制的目录和编号，目录中应当有 state.json
$ws = '实际工作区目录'
$id = '实际工作区编号'
.\SVoxelWB.exe --workspace $ws --connect $id | Out-String
.\SVoxelWB.exe --workspace $ws --request .\examples\workbench\read.json | Out-String
```

先对照窗口和 `building.regions.json` 核对原样例稿号、工作区编号、`rev=0`、`candidate_id=null`、该格为空气且未锁定。只有全部相符时，才提交一次候选。

```powershell
.\SVoxelWB.exe --workspace $ws --request .\examples\workbench\window.preview.json | Out-String
```

应显示 1 格待复核。保留后共 2,265 格，撤销后回到 2,264 格。重复同一个请求号会返回原回执。若想重做练习，请从原样例新建工作区。不要在自己的工程里直接重放示例请求。
