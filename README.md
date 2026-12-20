# LumaThesis

用 Rust 在本地整理研究材料、分析配对数据、绘制可编辑图表、追踪审稿证据，并导出 Word 与 LaTeX 稿件。可按单篇目录工作，也可用 MCP 和 Web 在同一个本机配置目录内管理多篇论文。

**LumaThesis is a local research workspace built in Rust.** Use the CLI, Web workspace, MCP service or Windows plugin to connect research notes, figures and reviews to a manuscript.

## LumaThesis 0.12.0

[下载 Windows x64 插件](https://github.com/zw8388527-ml/LumaThesis/raw/main/distribution/LumaThesis-0.12.0-windows-x64.zip) · [更新频道与 SHA-256](distribution/channel.json) · [双签名验证](SIGNING.md) · [兼容性说明](COMPATIBILITY.md)

**旧版用户请先备份。** 0.12.0 使用新程序名、独立的 Windows 发布证书和新更新地址。首次升级请[手动安装](WINDOWS.md)，确认原工作台和单篇任务可见后再恢复调度。已保存的文件、题名和证据摘要保持原样。[升级与数据迁移](MIGRATION.md)说明了不同任务目录的处理方式。

- 六个科研技能覆盖研究设计、写作、制图、独立审阅和交付。已有受管安装可用 `lumathesis skills update 目录` 迁移。请先备份并检查本地修改。
- MCP 工具采用 `lumathesis_` 和 `lumathesis5_` 前缀，资源使用 `lumathesis://`。请按照 [MCP 接口](MCP.md) 更新自定义脚本。已有工作台使用原配置目录，[旧版数据库](MIGRATION.md)支持离线预演、备份和导入。
- Windows 便携版为缺少默认配置的 Tectonic 单独准备 Fontconfig 配置和临时字体缓存。自动更新书目后，后台任务会验证生成的 PDF 和 Word，书目不变时复用已验证的文档。
- [TeX 运行时条件](RUNTIME_TEX.md)可处理最多 512 层的受控递归，按工程内显式授权的文件解析动态路径，并支持部分本地类、宏包及 xparse 参数。用[深层递归样稿](examples/runtime-tex/deep.tex)复核原稿和冻结稿的 PDF 摘要。
- [A&A 9.4 模板](AANDA.md)新增 `aanda-build`，检查常规论文和长作者名单的实际分页、单位与附录顺序。类文件需由作者自行提供。
- [书目自动更新](BIBER.md)可在后台监听获准的 HTTPS 地址。选择自动重建后，程序先生成并验证 PDF 与 Word，成功后才切换书目。联网、跟踪新内容与执行引擎均需显式授权。
- [开机与登录启动](STARTUP.md)支持 Windows 任务计划程序、macOS launchd 和 Linux systemd。可核对启动账户与任务名称。附带[Windows 重启验证脚本](scripts/biber-reboot.ps1)。
- [期刊预检](VENUES.md)新增 Research Notes of the AAS、Biogeosciences、Journal of Statistical Software、PLOS Medicine 和 Conservation Physiology。21 种期刊共 405 条规则，其中 148 条可自动检查、74 条为建议、183 条需作者确认。
- [版式复核](JOURNAL.md)增加了对最终 TeX 日志的检查。IEEE 样稿指定 T1 Times 字族，Elsevier 样稿保留带日期的页脚并去除尾随空白。
- [科研绘图](FIGURES.md)支持最多八个面板，按坐标自由摆放或跨行列组合数据图和节点示意图。组合图与单个面板均可导出 SVG、PDF 和 PNG。
- [多文件 TeX](TEX.md)支持带参宏、嵌套宏、图件和路径展开。使用本地 Biber 处理 biblatex 书目，重建后可核对并撤回修订。
- [期刊排版与审计](JOURNAL.md)附带 IEEEtran、elsarticle、acmart 和 article 四份示例配置。指定自己的模板和要求后，可排版到新目录，再逐项复查。
- Windows 发布包中的 EXE 带有自签名 Authenticode 签名和 RFC 3161 时间戳。系统默认不会信任自签名发布者。更新器独立核对内置证书、Ed25519 频道签名和 SHA-256。
- [在线研究实测](RESEARCH_QUALITY.md)记录公开论文查证、配对计算和缺失证据测试。

## 快速开始

准备稳定版 Rust 和 Cargo。建议使用最新稳定版，项目使用 Rust 2024 edition。基础示例无需 Python、Node.js、Pandoc、API 密钥或云服务。

```sh
git clone https://github.com/zw8388527-ml/LumaThesis.git
cd LumaThesis
cargo test --locked
cargo install --path . --locked
lumathesis --help
```

### 运行示例

~~~sh
lumathesis publication-cycle venue-profile ieee-access
lumathesis publication-cycle rules-check examples/venues/ieee-access.json examples/venues/submission.tex --json
lumathesis tex-resolve examples/runtime-tex/advanced.tex --include definitions.tex --include fragment.tex --allow-engine --word --output resolved
~~~

前两行可离线执行。第三行需要已缓存示例宏包的 Tectonic 和 Pandoc，输出目录必须尚未存在。只对已检查过的工程授权编译。需要远程书目时，可按[联合示例](TEX.md#运行时条件与已导入的远程书目)先导入，再选择分支。

### 尝试组合绘图与模板排版

以下示例使用仓库内的合成数据和演示稿。排版命令输出 TeX 源码及复查记录，实际生成 PDF 还要安装相应的 TeX 类、字体和工具。

```sh
lumathesis figmirror generate composite --config examples/multipanel.json
lumathesis figmirror check composite
lumathesis publication-cycle layout examples/journal/ieee.json examples/journal/pilot.tex ieee-draft
lumathesis publication-cycle layout-check examples/journal/ieee.json ieee-draft/main.tex --receipt ieee-draft/layout_receipt.json
```

### 多篇论文、MCP 和 Windows 插件

从命令行打开本地工作台，或用 MCP 客户端启动同一程序。两个入口使用相同的配置目录，建议在仓库外指定绝对路径。

```sh
lumathesis web --profile-root ./profile --open
# 在另一个终端查看工具或连接 MCP
lumathesis host tools --profile-root ./profile --tool lumathesis_open_task
lumathesis mcp --profile-root ./profile
```

| 入口 | 操作说明 |
| --- | --- |
| [Web 工作台](WEB.md) | 新建任务、配置材料、并排比较图件、确认选择、预览下载、提出返修 |
| [MCP 与宿主命令](MCP.md) | 注册成果、请求用户选择、验证证据、独立审核、核对 ZIP 交付 |
| [Windows x64 插件](WINDOWS.md) | 安装、注册 Codex、校验、更新、回退和卸载。在线更新请使用上方的发布包。另可在 [Windows 构建](https://github.com/zw8388527-ml/LumaThesis/actions/workflows/windows.yml) 的成功运行中下载构建产物 |
| [自动研究调度](AGENT.md) | 配置 Codex 或本地适配器、独立复核、问答续跑、控制时限、查询历史 |
| [旧库迁移](MIGRATION.md) | 预演、创建快照、导入旧任务、材料与成果校验、重新授权 |
| [旧版文件任务](LEGACY_API.md) | 接续旧任务、稿件修订、恢复备份、处理用户选择和准备投稿材料 |
| [旧版检查工具](LEGACY.md) | 翻译、中文引文、文风、篇幅、稿件完整性、结构化审稿、补充证据和投稿材料 |

`mcp` 是为客户端提供的标准输入输出服务，手动运行后会等待 JSON-RPC 消息。下面的单篇目录示例仍独立使用原有的 `init` 和 `serve`，不会自动并入多任务数据库。

### 从六组模拟数据到可编辑稿件

在仓库根目录运行。示例用虚构观测演示配对分析，稿件由作者预先写好。首次执行会新建 `demo`，再次查看时用 `lumathesis status demo`。

```sh
lumathesis init demo --title "配对观测示例" --materials examples
lumathesis material-inventory examples --output-dir demo
lumathesis reference-inventory examples --output-dir demo
lumathesis study examples/pairs.csv --before baseline --after treatment --id split --output-dir demo
lumathesis figures examples/pairs.csv --before baseline --after treatment --id split --output-dir demo
lumathesis manuscript-export examples/draft.md --output-dir demo/export
lumathesis record demo --stage study --note "六组模拟数据" study.md study.json paired_results.csv
lumathesis record demo --stage figures --note "检查配对图" paired.svg paired.figure.json
lumathesis record demo --stage followwriting --note "可编辑初稿" export/draft.docx export/draft.tex
lumathesis deliver demo --output demo.zip
lumathesis serve demo
```

打开最后一条命令打印的本机地址，预览 SVG 和文本、下载已登记文件、保存修改意见。用 Ctrl+C 停止服务。配对分析应得到 6 对观测，平均差约为 0.02833，双侧配对 t 检验 p 值约为 0.03024。缺失值、重复配对 ID 和无法计算的标准误会触发错误。

- `status` 检查登记文件是否变化。可用 `wait demo --after 4` 等待新版本。
- `record` 的文件路径相对于任务目录。可用 `--version` 防止覆盖过期决定。修订历史记录说明和哈希，保存旧稿需使用不同文件名或 `preserve-figure-revision`。
- `deliver` 默认打包所有已登记文件，也可显式指定子集。ZIP 内含 SHA-256 清单。发现哈希不符或目标 ZIP 已存在时停止。
- 请在仓库之外建立真实论文目录。示例输出、审稿记录和完整工作目录可能包含私有信息。服务仅监听 127.0.0.1，请勿转发含访问令牌的 URL。

## 工作流与工具

| 环节 | 常用命令 | 可以检查的内容 |
| --- | --- | --- |
| 研究 | `study`、`material-inventory`、`reference-inventory` | 文件分类、来源索引、配对差值、置信区间 |
| 写作 | `followwriting`、`revision-audit`、`author-voice-check` | 原文、修订、写作范例和研究证据的对应关系 |
| 图表 | `figures`、`figure-layout-probe`、`figure-comparison`、`figure-story-check` | SVG 文字边界、对照 PDF、图表声明及引用 |
| 证据审阅 | `evidence-grounded-review`、`results-validation-check`、`citation-bank-check` | 稿件哈希、审稿人角色、原文坐标、查证记录和未决问题 |
| 交付 | `manuscript-export`、`word-guard`、`latex-guard`、`publication-surface-check`、`deliver` | 导出结构、引用链接、内部批注、交付清单 |

输入 `lumathesis <命令> --help` 查看参数。多数检查命令同时接受连字符和下划线。常用退出码为 0 表示命令完成，1 表示检查失败或等待超时，2 表示执行或参数错误，3 表示执行凭据不匹配。诊断命令的成功不表示论文已通过同行评审。详见 [兼容性与输入说明](COMPATIBILITY.md)。

## 安装科研技能

LumaThesis 0.12 内嵌六个可离线安装的科研技能。先安装到空目录试用。实际使用时将下面的 `demo-skills` 换成宿主支持的技能目录，避免与同名安装冲突。

```sh
lumathesis skills list
lumathesis skills install demo-skills
lumathesis skills verify demo-skills
```

| 技能 | 适用任务 | 交付内容 |
| --- | --- | --- |
| [$lumathesis](skills/lumathesis/SKILL.md) | 新论文、整体返修、跨阶段接续 | 当前版本、待确认事项与下一步 |
| [$lumathesis-study](skills/lumathesis-study/SKILL.md) | 研究设计与证据整理 | 可复核的分析记录、结论与局限 |
| [$lumathesis-writing](skills/lumathesis-writing/SKILL.md) | 起草和改写 | 可编辑稿件及论据定位 |
| [$lumathesis-figures](skills/lumathesis-figures/SKILL.md) | 数据图、示意图与多面板排版 | 源数据对应关系、图件和图注 |
| [$lumathesis-review](skills/lumathesis-review/SKILL.md) | 独立审阅、查证和返修 | 带位置、证据和处理状态的意见 |
| [$lumathesis-deliver](skills/lumathesis-deliver/SKILL.md) | 投稿前检查与导出 | 经回读的稿件、附件和交付清单 |

智能体或作者负责实际阅读文献、判断证据与撰写正文。命令行不会自动编造研究结论或提交论文。

**从旧版升级**时，请用新程序对已有受管目录先执行 `lumathesis skills verify 目录`，再执行 `lumathesis skills update 目录`。关闭正在使用这些技能的会话，更新后重新加载。安装器会核对旧收据，遇到手工改动、缺失文件或同名目录时保留现场。可用 `lumathesis skills rollback 目录` 恢复上一版，或用 `lumathesis skills uninstall 目录` 卸载受管技能。Windows 插件的技能随[插件升级](WINDOWS.md)，无需重复安装。

## 依赖与许可

基础功能在本地执行。按需安装 LibreOffice 或 TeX 引擎生成 PDF，安装 Poppler 提取文本并做版面诊断，使用 Pandoc 处理 CSL、模板与复杂输入。引文核验默认离线，显式启用 `--online` 时由 curl 向 Crossref 发送待核验的 DOI 或题名。只对适合公开检索的元数据启用联网。

发布物附带 [MIT 许可证](LICENSE)。原始材料、任务记录和稿件默认保存在本机。
