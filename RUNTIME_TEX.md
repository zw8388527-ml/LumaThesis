# 使用实际 TeX 环境确定条件分支

有些条件依赖排版时的页码、栏宽和已加载的宏包。在可信稿件目录中，`tex-resolve` 可以用 Tectonic 执行这些条件，把实际走过的分支保存在新的可编辑工程里。常规的[工程扫描](TEX.md)、MCP 和期刊预检仍使用静态处理。需要运行时结果时，先用本命令生成副本，再用副本继续修订或检查。

## 生成示例

在仓库根目录运行下列命令。请先安装可从 PATH 启动的 Tectonic，准备用到的 TeX 资源缓存。`--word` 还需要 Pandoc，处理某些图片时需要 Poppler。运行时不会下载缺失的宏包。

~~~sh
quilltrace tex-resolve examples/runtime-tex/main.tex --include note.tex --output frozen --allow-engine --word
~~~

[主稿](examples/runtime-tex/main.tex)根据 `ifthen` 宏包、当前行宽和页码选择内容。[附加说明](examples/runtime-tex/note.tex)还会检查是否在第一页，并对实际行宽减去 10 pt 后的结果进行比较。在样例使用的 article 单栏环境中，第一页包含附加说明，第二页选中偶数页文字。未提供 `--include note.tex` 时，`\IfFileExists` 在隔离目录内看不到该文件，将选中缺少附加说明的分支。

| 文件 | 用途 |
| --- | --- |
| `frozen/main.tex`、`frozen/note.tex` | 选定分支后的源码，主稿和附件保留各自文件名 |
| `frozen/main.pdf` | 对照过原稿的 PDF |
| `frozen/main.docx` | 使用 `--word` 时生成的 Word 版本，文字依据冻结稿，分页、字体和引文格式可能不同 |
| `frozen/runtime.json` | 各文件的输入与输出 SHA-256、构建时间参数、条件位置与决定、Biber 信息和产品摘要 |

## 复核流程

1. 程序读取主稿及每个 `--include` 授权的文件，检查相对路径、文件类型、大小和受限指令。只把这些输入送入临时编译目录。可把 `--include` 重复多次，路径以主稿所在目录为准，使用正斜杠。
2. 用同一时间参数和缓存先编译一份基准 PDF。随后在两组独立的临时文件中给分支插入带随机标识的日志记录，分别编译并收集最后一轮的执行结果。每次 Tectonic 构建本身可包含多轮排版。
3. 两次记录须一致。两份跟踪版与基准 PDF 的字节摘要也须相同。若同一个源位置在不同调用中选中不同分支，例如同一个宏在奇数页和偶数页产生不同文字，则不能用一个固定分支表达，程序会停止。
4. 生成只保留实际分支的源稿，用现有工程流程解析其依赖，可选生成 Word。再用 Tectonic 编译冻结稿，验证 PDF 与基准的 SHA-256 一致。发布前重新读取获准的输入并核对摘要。输出目录须尚不存在，父目录须存在。

`decisions` 按文件名和源码位置排列。`source_bytes` 是原始 UTF-8 源文件的起始和结束偏移，包含起点、不包含终点。二选一条件的 `choice` 为 0 表示成立，1 表示否则。`\ifcase` 从 0 为分支编号，最后的兜底分支也有编号。无 `\else` 的条件会补记空分支。外层条件未选中的内层条件为 `null`，`executions` 为 0。若源码位置未执行且无法确定它属于未选中的分支，则停止生成。

## 与 Biber 一起使用

先依据[书目导入与更新说明](BIBER.md)把远程书目固定为本地快照。请将导入回执中的每个 `sources[].file` 作为 `--include` 参数传给 `tex-resolve`。例如，在包含本仓库[动态书目样稿](examples/remote-biber/runtime.tex)和对应 `pins.json` 的新目录中，仅对核实过的书目允许联网。

~~~sh
quilltrace biber-import runtime.tex --pins pins.json --output local.tex --allow-network
quilltrace tex-resolve local.tex --include qt-bib-1cbc26ff5153cc33fbd0f5c38a077b55489073445451c7618c0e605a45d093bc.bib --allow-engine --word --output frozen
~~~

本地构建沿用稿件流程的 BCF 校验、独立 Biber 工作目录以及受控的本地文献库映射。需要缓存了 biblatex 的 Tectonic 和兼容的 Biber。更新书目、修改正文、改变版式或切换 TeX 环境后，应从仍然保留条件的主稿重新生成新的目录。已经冻结的副本不会自动重算原始分支。

## 支持范围与限制

- 识别 `\ifnum`、`\ifdim`、`\ifodd`、`\ifcase`、`\ifdefined`、`\ifcsname`、`\ifx`、`\unless`、显式 `\newif` 开关，以及若干模式、引擎和盒子测试。支持常见的绝对尺寸、裸寄存器、`\value{page}`、`\numexpr` 和 `\dimexpr` 表达式。请给表达式加上终止符 `\relax`。
- 也识别常用带花括号的 `\ifthenelse`、`\IfFileExists` 和部分 etoolbox 条件。判断值由真实引擎提供，Rust 需要能辨认操作数和分支边界。条件必须在单一文件内闭合，暂不支持任意参数语法、运行时拼接文件路径或自定义控制序列构造。
- 每个工程至多 128 个文件、128 MiB、2048 个条件，条件至多嵌套 48 层。接受小写扩展名 `.tex`、`.bib`、`.png`、`.jpg`、`.jpeg`、`.pdf`。本地文件名使用字母、数字、点、短横线、下划线或加号。样式和类从受信的本地引擎缓存读取。书目与源码单个至多 8 MiB，图件单个至多 64 MiB。每次外部工具调用限时 90 秒。
- 运行需要显式提供 `--allow-engine`。Tectonic 使用 `--untrusted --only-cached`，但 TeX 可以运行程序逻辑，临时目录与静态指令检查无法代替系统级隔离。请只处理已审核且可信的源稿、附件和宏包。原始 PDF 与冻结 PDF 的一致性只对本次构建环境和输入成立，不能证明论文内容正确或符合投稿规范。

## 本地测试

~~~sh
cargo test --locked --test tex_runtime -- --include-ignored
cargo test --locked --test live_bibliography -- --include-ignored
~~~

实际编译测试需要上述本机工具、对应 TeX 缓存和 `pdftotext`。书目联测将同一条虚构文献放入临时快照缓存，不访问网络。
