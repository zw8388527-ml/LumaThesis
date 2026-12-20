# 安装与校验 LumaThesis 技能

请在可以运行 LumaThesis 的终端操作。安装路径指向包含六个技能目录的父目录。先用新的测试位置核对交付内容，再按宿主的配置选择实际路径。

```sh
lumathesis skills list
lumathesis skills install demo-skills
lumathesis skills verify demo-skills
```

成功后检查每个目录内的 SKILL.md。宿主重新扫描后应能发现以下六个入口。

| 调用名 | 用途 |
| --- | --- |
| `$lumathesis` | 选取起点，协调同一篇稿件 |
| `$lumathesis-study` | 研究设计、文献、数据和结果 |
| `$lumathesis-writing` | 写作、重写和翻译 |
| `$lumathesis-figures` | 图意、数据绘图和图件修订 |
| `$lumathesis-review` | 审读、复核和返修 |
| `$lumathesis-deliver` | 导出、回读和本地交付 |

技能正文从安装目录读取。查看二进制内嵌的研究方法也可以执行下列命令。这里使用本地模式，无需打开工作台。

```sh
lumathesis host methods --local --profile-root ./profile --stage research --format text
```

## 维护已受管的安装

先运行 verify。发现本地改动时，另存修改并比较差异。不要编辑安装回执来掩盖改动。升级使用新二进制执行 `lumathesis skills update demo-skills`，再校验一次。

0.11 及更早版本请沿用原技能目录。校验成功后，报告会列出原版本和升级提示。更新会一并切换六个入口，保留原安装回执和文件。遇到两份回执或同名目录冲突时，先备份整个目录并确认各文件的归属。

- 需要恢复上一份受管版本时，确认有相应备份并执行 `lumathesis skills rollback demo-skills`。
- 移除受管技能时使用 `lumathesis skills uninstall demo-skills`，保留需要的自定义稿和论文材料。

升级与移除只针对指定安装位置。更改技能后需按宿主方式刷新已加载的会话。
