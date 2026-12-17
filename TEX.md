# 多文件 LaTeX 稿件修订

旧版 1.0 文件任务进入 `canonical_paper_ready` 等成稿阶段后，可以通过 [原有四个稿件工具](LEGACY_API.md) 读取、修订、恢复和确认整套文稿。MCP 和 `quilltrace host` 使用同一实现。开始前请备份原目录，选择可信的本地任务和编译工具，把服务配置目录放在项目之外。

## 工程和工具

以下示例的 `--legacy-root` 为 `./job`，`integration_job.json` 中 `project_root` 为 `.`，`paper.output_dir` 为 `out`。目录如下。

```text
job/
  integration_job.json
  integration_state.json
  out/
    refs/sample.bib
    final_paper/
      demo.tex
      sample.cls
      local.sty
      parts/intro.tex
      parts/detail.tex
      figures/result.png
```

在任务的 `manuscript` 对象中声明主稿和所需产品。默认主稿取 `assembly.main_tex` 或 `out/final_paper/main.tex`。只维护源文件时可将两个 `require_*` 设为 `false`，已有产品将保持原样。

```json
{
  "source_file": "out/final_paper/demo.tex",
  "require_pdf": true,
  "require_word": true,
  "pdf_engine": "tectonic",
  "pdf_file": "out/final_paper/paper.pdf",
  "word_file": "out/final_paper/paper.docx"
}
```

例如，`sample.cls` 可以加载 `article`，`local.sty` 定义文稿宏。主稿可使用下面的结构。

```tex
\documentclass{sample}
\usepackage{local,graphicx}
\graphicspath{{figures/}}
\begin{document}
\input{parts/intro}
\include{parts/detail}
\includegraphics[width=5cm]{result}
\cite{john}
\bibliographystyle{plain}
\bibliography{../refs/sample}
\end{document}
```

| 所需产品 | 本机依赖与处理方式 |
| --- | --- |
| PDF | 在 PATH 中提供 Tectonic。`auto` 和 `tectonic` 使用 `--untrusted --only-cached`，构建前需要备好宏包、字体和 BibTeX 样式缓存。临时目录保留工程相对路径。 |
| Word | 在 PATH 中提供支持 `--sandbox` 的 Pandoc。Rust 展开被引用的正文，将本地 BibTeX 交给 `--citeproc`，把 PNG/JPEG 编为内嵌数据，并检查 DOCX 媒体哈希。 |
| Word 中嵌入 PDF 插图 | 另需 Poppler 的 `pdftoppm`。按 `\includegraphics[page=2]{...}` 指定的页码渲染为 PNG，默认第 1 页，最长边 2048 像素。原 PDF 文件不变。 |

## 路径宏和 Biber

含远程书目的工程可先运行 [biber-import](BIBER.md)，按明确批准的 HTTPS 地址与 SHA-256 生成本地副本。把任务主稿指向该副本再进行下列操作。编译、预检和修订不会直接加载网络地址。

`0.5.0` 可以在扫描过程中按源文件顺序展开常见路径宏。主稿、通过 `\input` 引入的宏文件、本地 `.cls` 与 `.sty` 共享定义。下面的写法既可放在主稿的导言区，也可以将定义移到单独的 `paths.tex` 中并用 `\input{paths}` 加载。

```tex
\documentclass{article}
\usepackage{graphicx}
\usepackage[backend=biber,style=numeric]{biblatex}
\def\ImageDir{figures}
\def\LitDir{../refs}
\newcommand{\LitFile}{\LitDir/sample.bib}
\newcommand{\JoinPath}[2]{#1/#2}
\newcommand{\Chapter}[2][parts]{\input{\JoinPath{#1}{#2}}}
\newcommand{\ShowPlot}[1]{\includegraphics[width=5cm]{#1}}
\graphicspath{{\ImageDir/}}
\addbibresource{\LitFile}
\begin{document}
\Chapter{intro}
\Chapter[parts]{detail}
\ShowPlot{result}
\cite{john}
\printbibliography
\end{document}
```

宏定义支持 `\newcommand`、`\renewcommand`、`\providecommand`、`\DeclareRobustCommand` 和简单的 `\def` 系列。可以使用 `#1` 到 `#9` 连续编号的花括号参数，以及首参数的方括号默认值。图件、子稿或文献路径最终必须能静态解析为本地文件。PDF 仍由 TeX 排版，清单、期刊审计和 Word 转换使用 Rust 展开的文本。修订只写回用户提交的改动，不会把整套宏展开后覆盖原文件。

### 根据条件选择稿件内容

扫描器按源文件的读取顺序更新本地宏和布尔开关。所选分支用于构造可编辑文件清单、期刊审计和 Word 正文。未选分支中的图件、章节和文献引用无需存在，显式禁用的写文件或外部命令仍会被拦截。PDF 使用原始 TeX 源码编译。下例只会读取 `parts/accepted.tex` 和 `parts/methods.tex`。

```tex
\documentclass{article}
\usepackage{ifthen}
\newif\ifshowmethods
\showmethodstrue
\def\Track{accepted}
\newcounter{edition}
\setcounter{edition}{2}
\begin{document}
\ifcase\value{edition}
  \input{parts/internal}
\or
  \input{parts/review}
\or
  \input{parts/accepted}
\else
  \input{parts/other}
\fi
\ifshowmethods
  \ifnum\numexpr\value{edition}*3\relax>5
    \input{parts/methods}
  \fi
\fi
\ifthenelse{\equal{\Track}{accepted}\AND\NOT\isodd{\value{edition}}}
  {Camera copy.}{Draft text.}
\end{document}
```

- 分支支持嵌套的 `\iftrue`、`\iffalse`、`\ifdefined`、`\ifcsname`、`\ifx`、单字符 `\if`、`\ifnum`、`\ifodd`、`\ifdim`、`\ifcase` 及 `\unless`。整数表达式支持十进制、括号、加减乘除和 `\numexpr`。长度比较支持 `pt`、`pc`、`in`、`cm`、`mm`、`bp`、`sp` 等绝对单位，临界值请以 TeX 的定点舍入结果为准。
- 可用 `\newif`、`\newboolean`、`\setboolean` 设置开关。`\ifthenelse` 可组合 `\boolean`、`\equal`、`\isodd`、`\isundefined`、`\lengthtest`、数值比较、逻辑运算及 `\( … \)` 分组。也可用 `\ifdef`、`\ifdefstring`、`\ifdefempty`、`\ifcsdef`、`\ifstrequal` 等常见判断。编译时需在稿件中加载对应的 `ifthen` 或 `etoolbox` 宏包。
- 局部符号支持花括号和 `\begingroup` 分组。支持自建计数器和显式赋值，不推断页码、章节或浮动体的运行时编号。定义判断只识别工程声明和一组常用基础命令，未登记的名字按未定义处理。若依赖外部宏包隐式定义或引擎状态，请先改成显式开关。
- 单个源文件或宏展开内的条件必须完整闭合，最多嵌套 48 层。未知条件命令、无法计算的比较、溢出和除零都会停止扫描。若改变开关后需要新增或移除依赖，请先在本地更新整个工程并重新读取清单。修订接口只接受已登记的同一组文件。

### 构建 Biber 工程

需要 biblatex 和 Biber 的 PDF 工程请把兼容的 `biber` 或 `biber.exe` 放入 PATH。文献库使用 UTF-8。已实测的组合为 Tectonic 0.17、biblatex 3.17 和 Biber 2.17。其他版本请根据本地缓存中 biblatex 所需的控制文件版本匹配 Biber。仅编辑源文件和生成 Word 无需 Biber。

当 `project.biber` 为 `true` 且要求 PDF 时，程序执行以下步骤。

1. 在隔离副本中暂停 `logreq` 的自动外部程序请求，先运行一次 Tectonic 生成 `.bcf`。
2. 校验 XML 和每个数据源，只接受项目清单中的本地 `.bib`。拒绝网络地址、通配符、外部实体、用户自定义数据映射和越界文件。
3. 将文献库复制为独立目录中的固定文件名，改写控制文件中的数据源，并运行 `biber --noconf control`。不会运行工程的配置脚本。
4. 检查 `.bbl` 和日志，将结果交回临时 TeX 工程继续排版。文献未解析、版本不匹配或工具缺失时保留原稿及已有产品。

成功后可核对修订目录下的 `biber/control.bcf`、`biber/control.bbl`、`biber/source-*.bib` 和 `rebuild-receipt.json` 中的 `build.biber`。回执记录 Biber 版本、输入映射和产物 SHA-256。撤回时根据备份中的源文件与文献库重新构建，主稿目录中无需保留中间文件。Word 仍使用 Pandoc 的 citeproc 排版，文献样式可能与 PDF 不同。

## 运行时条件与已导入的远程书目

[运行时解析](RUNTIME_TEX.md)支持有终止条件的递归、文档钩子、跨文件生成名称，也可以在可信稿件中处理受限的 `\csname` 名称、跨页多次调用、重复 `\input` 和普通 TeX 循环。例子见 [repeated.tex](examples/runtime-tex/repeated.tex)。若已用 [biber-watch](BIBER.md) 启用后台书目更新，请先停止或复制已核对的快照，保证整个构建过程中输入一致。

写作和期刊审计默认使用静态展开。遇到页码、版心尺寸或宏包定义的条件时，可单独调用 [tex-resolve](RUNTIME_TEX.md) 生成一个新目录，保留原始工程。完成后将需要审阅或导出的稿件指向该目录的 TeX。源文件、书目、字体或版式改变后应重新求值。

如果稿件中的递归调用超过静态扫描上限，或依赖本地宏包、xparse 可选参数及动态生成的路径，请参考[深层递归与宏包样稿](RUNTIME_TEX.md#深层递归动态路径和本地宏包)。运行时流程允许至多 512 层有终止条件的宏调用。附加的 `.sty`、`.cls`、章节及图件均须逐个传给 `--include`。动态路径只可指向已授权的工程内文件。

[联合样例](examples/remote-biber/runtime.tex)使用一条虚构的文献记录。把该文件与同目录的 `pins.json` 复制到一个新目录，检查过示例内容后在该目录运行以下命令。首条命令需要联网，后续构建可离线完成。若网络使用特殊的 DNS 代理，请先阅读[下载限制](BIBER.md)。

~~~sh
quilltrace biber-import runtime.tex --pins pins.json --output local.tex --allow-network
quilltrace biber-refresh runtime.tex --pins pins.json --output local.tex
quilltrace tex-resolve local.tex --allow-engine --word --include qt-bib-1cbc26ff5153cc33fbd0f5c38a077b55489073445451c7618c0e605a45d093bc.bib --output resolved
~~~

打开 `resolved/local.pdf` 和 `resolved/local.docx` 核对选择结果。示例默认使用较宽版心，第二页应显示偶数页的段落。`resolved/runtime.json` 记录源文件与输出的摘要、运行时选择和使用的书目。最后一条命令的 `--include` 取自当前 `biber-refresh` 输出的 `sources[].file`。更新过书目时要使用该轮报告中的文件名，并改用新的输出目录。

`biber-refresh` 切换的是导入副本当前引用的书目。添加 `--rebuild --allow-engine` 可在切换前将 PDF 与 Word 放入新的版本目录，保留原有文档。编辑正文前宜保留独立副本。需要长时间自动检查时见[监听与回退说明](BIBER.md)。

## 读取和保存

```sh
quilltrace host --profile-root ./profile --legacy-root ./job paperspine5_manuscript_status --arguments '{"job_path":"integration_job.json"}'
```

PowerShell 或参数较长时，也可将 JSON 写入 UTF-8 文件，用 `--arguments-file request.json` 传入。接口返回 `available=false` 时请先检查 `reason`。可读时，`project.root_file` 和 `project.files[].path` 都是相对 `project_root` 的路径，分隔符统一为 `/`。清单列出各文件的 `kind`、`size`、`sha256` 和 `editable`。多文件工程还在总计 2 MiB 范围内提供可编辑文件的 UTF-8 `content`，其余内容请从本地原稿读取。

`hashes.source_sha256` 只覆盖主稿。多文件工程还返回 `hashes.project_sha256`，它覆盖按路径排序的文件清单及各项内容哈希。请把两个哈希都带回保存请求。单文件稿件仍接受只包含 `base_source_sha256` 和 `sections` 的旧请求。

以下示例将 `parts/detail.tex` 替换为给出的完整文本。请将三个占位符换成刚读取的哈希，保存到 `request.json`。

```json
{
  "job_path": "integration_job.json",
  "revision": {
    "base_source_sha256": "<hashes.source_sha256>",
    "base_project_sha256": "<hashes.project_sha256>",
    "files": [
      {
        "path": "out/final_paper/parts/detail.tex",
        "base_sha256": "<该文件的 sha256>",
        "content": "\\section{Details}\nRevised text.\n"
      }
    ]
  }
}
```

```sh
quilltrace host --profile-root ./profile --legacy-root ./job paperspine5_save_manuscript_revision --arguments-file request.json
```

- `files` 可一次替换多份清单中 `editable=true` 的文件，包括子稿、主稿、本地类、宏包和文献库。图片与 BibTeX 样式只读。
- `sections` 和 `front_matter` 编辑主稿原有的顶层章节。它们可以与子文件编辑合用。若通过 `files` 替换主稿，请省略 `sections`。无标题主稿回传默认“正文”时会保留无标题结构。
- 同一次修订不能添加、移除或重命名依赖。目录结构需要变化时，请先单独整理本地项目，再重新读取状态。任何源稿、图件或样式的内容变化都会改变项目哈希。
- 如需同时防止任务状态被其他客户端修改，可在请求顶层附上 `expected_version`，其值取 `paperspine5_status` 的 `state.task_version`。

## 失败、恢复和确认

程序在 `out/manuscript_revisions/<修订编号>/` 下保存 `before/`、`candidate/` 和构建记录。任务可通过 `manuscript.revision_dir` 改变位置。备份包含引用到的全部源文件、依赖及已存在的产品。所需构建全部成功并重新核对原稿哈希后，程序才会逐个替换文件。编译失败会保留原稿及产品，并写入 `rebuild-failure.json`。修复依赖或候选稿后请基于新状态再次提交。替换过程中发生错误时会尝试从备份回滚已替换文件。多文件替换不能保证在断电或进程被强制终止时整体完成。

保存结果中的 `manuscript.revision.revision_id` 用于恢复到该次修改之前。调用 `paperspine5_restore_manuscript_revision` 时传入以下参数。

```json
{
  "job_path": "integration_job.json",
  "request": {"revision_id": "<要撤回的修订编号>"}
}
```

恢复会核对 `rebuild-receipt.json`、备份哈希及当前依赖，重新编译产品并创建一次新的修订。只读图件变化时需要先恢复对应原文件。若其他人改过可编辑源稿，默认拒绝覆盖，请先核对工作区。如确定要覆盖这些修改，可在 `request` 中带上当前的 `base_project_sha256`。不要把任务目录内的本地哈希记录当作可防止恶意篡改的数字签名。

每次修订或恢复都会使旧审核失效。刷新四组回执与进度报告后，使用最新的 `revision_id` 和完整 `hashes` 调用 `paperspine5_confirm_manuscript_revision`，并在本机 Web 中完成人工确认。多文件工程还会比对最新输入和各项产品、回执、进度文件的修改时间。

## 支持范围

- 可识别静态 `\input`、`\include`、`\subfile`、`\documentclass`、`\LoadClass`、`\usepackage`、`\RequirePackage`、`\bibliography`、`\addbibresource`、`\bibliographystyle`、`\graphicspath` 与 `\includegraphics`。普通相对路径以主稿所在目录为基准，允许在项目范围内使用 `../`。内置宏包和系统类由本地 TeX 缓存提供。
- 静态展开无法模拟跨文件未闭合的条件、复杂分组、延迟赋值、动态构造的控制序列、分隔参数及专用脚本。遇到这类命令时可能拒绝文稿或得到与 TeX 不同的结果。请复核输出中的公式、图注和引文。暂未启用 `latexmk`、`xelatex`、`pdflatex` 或项目自定义构建脚本。
- 扫描会跳过注释和常见逐字环境，拒绝循环引用、链接、越界路径和直接文件写入、外部命令等指令。静态扫描无法理解所有 TeX 宏，编译器的受限模式也无法代替系统级隔离。请勿对来源不明的文件启用编译。
- 限制为每个工程 512 个文件、32 层嵌套、4096 个引用、总计 128 MiB。单个文本文件最多 8 MiB，单个图件最多 64 MiB。宏展开和文件引用合计最多嵌套 48 层，宏生成文本累计最多 32 MiB。单次外部工具调用超时为 90 秒。

## 本地复核

常规测试在没有 TeX 环境的机器上也能运行。真实编译测试还需要已缓存宏包的 Tectonic、匹配本地 biblatex 的 Biber、Pandoc、`pdftotext` 与 `pdftoppm`。它会回读两种产品，检查图件和文献，制造编译错误验证原稿保留，再恢复修订并回读。

```sh
cargo test --locked --test tex_project
cargo test --locked --test tex_project -- --ignored
```
