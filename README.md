# QuillTrace

用 Rust 在本地整理研究材料、分析配对数据、绘制可编辑图表、追踪审稿证据，并导出 Word 与 LaTeX 稿件。可按单篇目录工作，也可用 MCP 和 Web 在同一个本机配置目录内管理多篇论文。

**QuillTrace is an independent Rust implementation of the PaperSpine V6 Skills Pack workflow.** It combines a local CLI, six agent skills, a shared SQLite-backed MCP and Web service, and a native Windows x64 plugin. The research agent or author supplies scientific judgment, writing and independent review.

## 0.10.1

[下载 Windows x64 插件](https://github.com/zw8388527-ml/QuillTrace/raw/main/distribution/QuillTrace-0.10.1-windows-x64.zip) · [更新频道与 SHA-256](distribution/channel.json) · [双签名验证](SIGNING.md) · [兼容性说明](COMPATIBILITY.md)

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
git clone https://github.com/zw8388527-ml/QuillTrace.git
cd QuillTrace
cargo test --locked
cargo install --path . --locked
quilltrace --help
```

### 运行示例

~~~sh
quilltrace publication-cycle venue-profile ieee-access
quilltrace publication-cycle rules-check examples/venues/ieee-access.json examples/venues/submission.tex --json
quilltrace tex-resolve examples/runtime-tex/advanced.tex --include definitions.tex --include fragment.tex --allow-engine --word --output resolved
~~~

前两行可离线执行。第三行需要已缓存示例宏包的 Tectonic 和 Pandoc，输出目录必须尚未存在。只对已检查过的工程授权编译。需要远程书目时，可按[联合示例](TEX.md#运行时条件与已导入的远程书目)先导入，再选择分支。

### 尝试组合绘图与模板排版

以下示例使用仓库内的合成数据和演示稿。排版命令输出 TeX 源码及复查记录，实际生成 PDF 还要安装相应的 TeX 类、字体和工具。

```sh
quilltrace figmirror generate composite --config examples/multipanel.json
quilltrace figmirror check composite
quilltrace publication-cycle layout examples/journal/ieee.json examples/journal/pilot.tex ieee-draft
quilltrace publication-cycle layout-check examples/journal/ieee.json ieee-draft/main.tex --receipt ieee-draft/layout_receipt.json
```

### 多篇论文、MCP 和 Windows 插件

从命令行打开本地工作台，或用 MCP 客户端启动同一程序。两个入口使用相同的配置目录，建议在仓库外指定绝对路径。

```sh
quilltrace web --profile-root ./profile --open
# 在另一个终端查看工具或连接 MCP
quilltrace host tools --profile-root ./profile --tool paperspine_open_task
quilltrace mcp --profile-root ./profile
```

| 入口 | 操作说明 |
| --- | --- |
| [Web 工作台](WEB.md) | 新建任务、配置材料、并排比较图件、确认选择、预览下载、提出返修 |
| [MCP 与宿主命令](MCP.md) | 注册成果、请求用户选择、验证证据、独立审核、核对 ZIP 交付 |
| [Windows x64 插件](WINDOWS.md) | 安装、注册 Codex、校验、更新、回退和卸载。在线更新请使用上方的发布包。另可在 [Windows 构建](https://github.com/zw8388527-ml/QuillTrace/actions/workflows/windows.yml) 的成功运行中下载构建产物 |
| [自动研究调度](AGENT.md) | 配置 Codex 或本地适配器、独立复核、问答续跑、控制时限、查询历史 |
| [旧库迁移](MIGRATION.md) | 预演、创建快照、导入旧任务、材料与成果校验、重新授权 |
| [旧版文件任务](LEGACY_API.md) | 接续旧任务、稿件修订、恢复备份、处理用户选择和准备投稿材料 |
| [旧版检查工具](LEGACY.md) | 翻译、中文引文、文风、篇幅、稿件完整性、结构化审稿、补充证据和投稿材料 |

`mcp` 是为客户端提供的标准输入输出服务，手动运行后会等待 JSON-RPC 消息。下面的单篇目录示例仍独立使用原有的 `init` 和 `serve`，不会自动并入多任务数据库。

### 从六组模拟数据到可编辑稿件

在仓库根目录运行。示例用虚构观测演示配对分析，稿件由作者预先写好。首次执行会新建 `demo`，再次查看时用 `quilltrace status demo`。

```sh
quilltrace init demo --title "配对观测示例" --materials examples
quilltrace material-inventory examples --output-dir demo
quilltrace reference-inventory examples --output-dir demo
quilltrace study examples/pairs.csv --before baseline --after treatment --id split --output-dir demo
quilltrace figures examples/pairs.csv --before baseline --after treatment --id split --output-dir demo
quilltrace manuscript-export examples/draft.md --output-dir demo/export
quilltrace record demo --stage study --note "六组模拟数据" study.md study.json paired_results.csv
quilltrace record demo --stage figures --note "检查配对图" paired.svg paired.figure.json
quilltrace record demo --stage followwriting --note "可编辑初稿" export/draft.docx export/draft.tex
quilltrace deliver demo --output demo.zip
quilltrace serve demo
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

输入 `quilltrace <命令> --help` 查看参数。多数上游检查命令也接受原脚本名去掉 `.py` 的下划线写法。常用退出码为 0 表示命令完成，1 表示检查失败或等待超时，2 表示执行或参数错误，3 表示执行凭据不匹配。诊断命令的成功不表示论文已通过同行评审。详见 [兼容性与输入说明](COMPATIBILITY.md)。

## 安装科研技能

二进制内嵌六个技能，沿用 `paper-spine` 和各阶段的技能名。先安装到空目录试用。实际使用时将下面的 `demo-skills` 换成宿主支持的技能目录，避免与同名安装冲突。

```sh
quilltrace skills list
quilltrace skills install demo-skills
quilltrace skills verify demo-skills
```

宿主可调用 `$paper-spine` 完成整体流程，也可单独调用 `$paper-spine-study`、`$paper-spine-followwriting`、`$paper-spine-figures`、`$paper-spine-review` 或 `$paper-spine-deliver`。智能体负责阅读真实文献和写作。命令行不自动生成研究结论。安装新版二进制后可执行 `skills update`。同一目录也支持 `skills rollback` 和 `skills uninstall`。文件已被手动修改时会保留现场。

## 依赖与来源

基础功能在本地执行。按需安装 LibreOffice 或 TeX 引擎生成 PDF，安装 Poppler 提取文本并做版面诊断，使用 Pandoc 处理 CSL、模板与复杂输入。引文核验默认离线，显式启用 `--online` 时由 curl 向 Crossref 发送待核验的 DOI 或题名。只对适合公开检索的元数据启用联网。

本项目基于 [WUBING2023/PaperSpine](https://github.com/WUBING2023/PaperSpine/tree/fc38fab29c0f744c601fa41a07bd665c8ca8b4be) 和 [V6.0.0-beta.2 Skills Pack](https://github.com/WUBING2023/PaperSpine/releases/tag/v6.0.0-beta.2) 独立改写。沿用并调整了技能文本、Web 插件的 JSON 协议定义、数据规则、测试样例和可选 Pandoc Lua 过滤器。原作者版权及许可见 [MIT License](LICENSE)。本仓库独立维护，未包含上游旧版运行环境、官网和发布基础设施。
