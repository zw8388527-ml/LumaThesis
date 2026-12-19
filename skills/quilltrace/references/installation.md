# 安装与校验 QuillTrace 技能

请在可以运行 QuillTrace 的终端操作。安装路径指向包含六个技能目录的父目录。先用新的测试位置核对交付内容，再按宿主的配置选择实际路径。

```sh
quilltrace skills list
quilltrace skills install demo-skills
quilltrace skills verify demo-skills
```

成功后检查每个目录内的 SKILL.md。宿主重新扫描后应能发现以下六个入口。

| 调用名 | 用途 |
| --- | --- |
| `$quilltrace` | 选取起点，协调同一篇稿件 |
| `$quilltrace-study` | 研究设计、文献、数据和结果 |
| `$quilltrace-writing` | 写作、重写和翻译 |
| `$quilltrace-figures` | 图意、数据绘图和图件修订 |
| `$quilltrace-review` | 审读、复核和返修 |
| `$quilltrace-deliver` | 导出、回读和本地交付 |

技能正文从安装目录读取。查看二进制内嵌的研究方法也可以执行下列命令。这里使用本地模式，无需打开工作台。

```sh
quilltrace host methods --local --profile-root ./profile --stage research --format text
```

## 维护已受管的安装

先运行 verify。发现本地改动时，另存修改并比较差异。不要编辑安装回执来掩盖改动。升级使用新二进制执行 `quilltrace skills update demo-skills`，再校验一次。

- 需要恢复上一份受管版本时，确认有相应备份并执行 `quilltrace skills rollback demo-skills`。
- 移除受管技能时使用 `quilltrace skills uninstall demo-skills`，保留需要的自定义稿和论文材料。

升级与移除只针对指定安装位置。更改技能后需按宿主方式刷新已加载的会话。
