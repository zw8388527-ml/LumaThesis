# 适用范围与兼容性

本版以 [V6 Skills Pack](https://github.com/WUBING2023/PaperSpine/releases/tag/v6.0.0-beta.2) 和同版本 Windows Web 插件为主要移植对象，另含部分旧版检查器。Windows 插件参考包 SHA-256 为 `060b8507960997a23b5333b6e2e610540dc38fa5eeac2deec5401731f24ec47c`。官方技能包 SHA-256 为 `059ccbdf2251321eecf8c1d726d387c62d14ed4244b9a33e0736059d07feeb88`，与[上游清单](https://github.com/WUBING2023/PaperSpine/blob/fc38fab29c0f744c601fa41a07bd665c8ca8b4be/website/v6/downloads/channel.json)一致。技能、方法说明和数据约定保留原出处。命令行与检查规则采用 Rust 实现。

## 功能对应

| 上游功能 | QuillTrace 实现及边界 |
| --- | --- |
| V6 六个技能 | 保留技能名和科研方法。安装器内嵌文件，校验 SHA-256，检测本地更改，提供手动更新和回退。未对接上游自动更新频道。 |
| 材料、分析与图表 | `material-inventory` 和 `reference-inventory` 处理本地文件。新增配对分析和可编辑 SVG。实验设计及其他统计模型由科研人员或宿主完成。 |
| 参考写作与作者语言 | `followwriting` 检查逐段证据，`revision-audit` 计算改动，`author-voice-check` 检查语言和授权记录。相似度与自然语言规则可能与上游不同。 |
| 引文 | `citation-bank-check`、`citation-quality-audit`、`citation-verification-en` 支持本地元数据审计和可选 Crossref 核验。离线检查不会冒充联网查证，真实接口响应仍需复核。 |
| 自动绘图 | [FigMirror](FIGURES.md) 生成、校验并排名数据图和示意图。支持 1 至 8 个面板、坐标或网格排布。节点关系、图表数据及参考证据需显式提供。自动选择受证据与阈值约束，无法替代人工视觉审稿。 |
| 期刊 | [期刊审计](JOURNAL.md) 支持模板排版、规则、投稿包、返修和转投检查。示例覆盖四类 TeX 文档类，另有 [A&A 9.4 编译检查](AANDA.md)和[21 份期刊初投资料](VENUES.md)。其他期刊的细则依赖提供的模板和证据。使用提供的刊物资料，不自动获取最新投稿政策。 |
| 图表 | `figure-story-check`、`figure-reference-check`、`preserve-figure-revision` 处理声明、来源和历史。几何检查读取静态 SVG，未执行上游 Matplotlib 脚本与散点偏移检测。对照 PDF 使用 144 dpi 栅格化 PDF 输入，SVG 保留矢量。裁切不适合脱敏。 |
| 审稿 | `results-validation-check` 和 `evidence-grounded-review` 验证可追溯性。人工与 AI 意见可做对齐及汇总。校验合规的 BLOCKED 记录本身也能成功，务必看 synthesis。 |
| 稿件与交付 | `word-guard`、`latex-guard`、`manuscript-export`、`publication-surface-check` 支持正文及常见结构。[多文件 TeX](TEX.md) 支持带参宏、嵌套输入、静态条件、[显式启用的运行时求值](RUNTIME_TEX.md)和[远程书目更新、恢复及 PDF 与 Word 自动重建](BIBER.md)。支持[系统自启](STARTUP.md)、受限递归、动态宏名、可解析的已授权文件路径和部分本地类及宏包。复杂分组、依赖运行时副作用的路径、任意宏包回调、Word 页眉页脚、模板专属表格修复和 PDF 链接仍需人工检查。 |
| 视觉诊断 | `visual-readiness-check` 检查页面像素、图表资产和审阅记录。未逐项移植原版背景色检测。页眉页脚探针使用 Poppler 的单词边界，拒绝旋转页面。 |
| 旧版检查 | `artifact-check` 识别上游旧输出目录，覆盖缺失项、阶段依赖、语言、部分内容及哈希。完整引文、作者语言和图表检查需单独执行。其他旧版工具见 `--help`。 |
| 本地工作台 | 任务保存在独立的 `.quilltrace/task.json` 中。支持版本、反馈、下载和预览。保留原单篇工作方式。 |
| 多任务工作台与 MCP | [Web](WEB.md) 和 [MCP](MCP.md) 共用新 SQLite 存储，支持版本并发、只读材料、选择、成果、审核、交付和部分阶段流程。已注册参考插件全部 34 个 paperspine5_ 工具名。任务字段、权限和历史记录仍有差异，见 [MCP 对照](MCP.md)。 |
| Windows x64 | [本地插件](WINDOWS.md) 支持打包、安装、Codex 注册、诊断、固定 GitHub 频道在线更新、离线校验、回退及卸载。自动更新校验 HTTPS、[Ed25519 频道签名与 Authenticode 证书](SIGNING.md)和多层 SHA-256。系统默认不信任此自签名证书。手动首次安装需自行核对。 |
| 自动研究 | [调度器](AGENT.md) 按任务推进、持久化、限时、暂停答复、取消、独立进程复核。使用 Codex 或本地程序。[在线实测](RESEARCH_QUALITY.md)只覆盖三个研究样例。提示词与宿主恢复策略仍有差异。 |
| 旧数据库 | [迁移工具](MIGRATION.md) 读取支持的内核与事件库，导入校验过的成果和历史。旧授权、独立审核结论和可执行环境需重新确认。 |
| 旧文件任务 | [兼容接口](LEGACY_API.md) 支持稿件和发布周期操作。可在隔离目录重建工程。期刊专属排版与编辑判断仍需复核。 |
| 补充审计 | [八项旧版命令](LEGACY.md) 覆盖翻译、投稿、审阅与中文引文等场景。未覆盖全部 V5 脚本、官网、社区图谱和发布后台。 |

## 写作证据示例

`quilltrace followwriting before.md after.md --anchors passages.json --output audit.json` 会检查四段原文能否找到，并记录对应行号和文件哈希。下面是输入结构示例，各处摘录须替换为真实文段。范例与证据文件位于 passages.json 所在目录或其下级目录，分别说明写作方式和研究事实。

```json
[
  {
    "original": "12 rows",
    "revised": "12 examples",
    "reference": "guide.md",
    "exemplar": "Sample",
    "source": "data.txt",
    "evidence": "n=12"
  }
]
```

数值改变时检查返回 1，无法定位摘录时返回 2。出现重复文本时需结合上下文核对。此命令不判断研究是否可信，也不自动改写作者的文稿。

## 审稿证据与版面检查

生成审稿计划后，真实审阅者依据[证据约定](skills/paper-spine/references/evidence-grounded-review.md)记录检查过程，再验证与稿件的绑定。

```sh
quilltrace evidence-grounded-review plan demo --manuscript examples/draft.md
quilltrace evidence-grounded-review validate demo/evidence_review.json --manuscript examples/draft.md --json
quilltrace latex-guard examples/mini_paper.tex --bib examples/references.bib --markdown
```

以下命令使用可选的 LibreOffice 和 Poppler。PDF 查看器仍应逐页检查成品。文字提取失败时导出的文件会保留，检查会提示未完成。

```sh
quilltrace manuscript-export examples/draft.md --output-dir print --formats docx tex pdf --pdf-engine soffice
quilltrace visual-readiness-check --inspect-pdf print/draft.pdf --json
quilltrace pdf-reserved-band-probe print/draft.pdf --footer-mm 15 --report print/footer.json
```

对采用原版目录的任务，在 `final_paper/paper.pdf` 就绪后运行 `quilltrace visual-readiness-check ROOT --prepare`。检查渲染文件，完成 `visual_audit_manifest.json` 中的实际审阅记录后，去掉 `--prepare` 复核。准备操作将审阅状态写成 pending，先前的清单会保存到新的渲染目录。

## 开发与验证

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --release --locked
```

本地开发验证环境为 macOS Apple Silicon，另对 Windows x64 交叉编译，Windows 原生验证见 [Actions 运行记录](https://github.com/zw8388527-ml/QuillTrace/actions/workflows/windows.yml)。仓库内测试覆盖正常与失败流程，包含上游样例和独立构造的回归用例。未承诺所有旧版命令、退出码、JSON 字段和启发式阈值完全相同。已抽检真实联网文献查证、Pandoc 转换与 TeX 编译。其他模型、工具版本和系统配置需另行验证。只对可信的本地输入使用外部编译器、模板和 Lua 过滤器。
