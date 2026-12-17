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

## 动态生成宏与多次执行

在仓库根目录运行以下示例。完整源码见 [repeated.tex](examples/runtime-tex/repeated.tex)。

~~~sh
quilltrace tex-resolve examples/runtime-tex/repeated.tex --allow-engine --word --output readings
~~~

1. 第一页把 `\series` 的值与数字 1 拼成控制序列名 `leaf1`。两次用选择器调用，一次直接调用。三个参数 3、6、2 依次得到 Odd、Large、Small。
2. 同一个标签宏在两页上分别输出 Morning 和 Afternoon。以前需要把宏手动拆开，现在按调用位置记录各自的选择。
3. 第二页的 `\loop … \repeat` 由实际的 TeX 计数器控制。四次判断奇偶的记录是 `[0, 1, 0, 1]`。嵌套的 `\ifcase` 只在奇数轮执行，记录为 `[1, 3]`。冻结稿会把四次执行分开写出，重复的两段 Paired reading 都会保留。

普通带参宏支持连续参数、花括号调用、可选首参及多层调用。准备副本时，程序把带条件的宏及其外层包装按每次调用展开，留下保留参数形式的空声明供存在性测试使用。请修改原始稿件来改变这些宏的行为。多次从主文件或子文件字面调用同一份获准的 `\input` 时，后续调用会使用 `qt-repeat-序号.tex`，便于分别保留不同页面的选项。不要让自己的文件与这些名称冲突。

动态名称要求目标在此前声明。程序按照源稿里的顶层 `\input` 和 `\include` 顺序共享名称，文件名和 `--include` 参数顺序不决定可见性。参数只授权读取相应文件。能够预先解析并核准的顶层动态输入也可提供名称。条件分支、局部分组和从未读入的附件不能向外提供名称。可用 `\expandafter\def\csname …\endcsname`、相应的 `\gdef`、`\edef`、`\xdef` 和常用的 `\newcommand` 写法。名称由字母开头，限 96 个 ASCII 字母或数字。支持已知字面量、简单常量拼接、单个带花括号的字面选择参数和 `\ifcsname` 测试。带数字的名称会编码成字母别名。未知目标、生成文件操作和无法消除的名称构造会中止解析。仅支持用词法规则可以拆解的写法。

## 递归、跨文件名称和延迟执行

~~~sh
quilltrace tex-resolve examples/runtime-tex/advanced.tex --include definitions.tex --include fragment.tex --allow-engine --word --output advanced
~~~

打开 `advanced/advanced.pdf` 和 `advanced/advanced.docx`。第一节的倒数顺序应为 4、3、2、1，两个互调宏的输出为 ABABAstop。主稿提供前缀，[定义文件](examples/runtime-tex/definitions.tex)用此前缀声明带数字的宏和选择器。第一页直接调用得到 amber，第二页在[另一个子文件](examples/runtime-tex/fragment.tex)用选择器得到 blue。[主稿](examples/runtime-tex/advanced.tex)还在分组结束后检查页码，在赋值后打印 ready，并在文档结束时检查第二页。

- 递归调用支持带条件的直接递归与相互调用。可用 `\number\numexpr#1-1\relax` 等整数字面量加减式传递下一步参数，也可由真正的 TeX 计数器控制停止。Rust 为每层调用准备独立的跟踪点。超过预展开上限时，边界处保留未定义的保护命令。若排版实际走到该处，首次跟踪立即失败，不会交付截断结果。无条件自调用、无保护的互调和不明确的重定义会被拒绝。
- 文档阶段支持顶层 `\AtBeginDocument`、`\AtEndDocument` 及 `\AddToHook` 的 `begindocument/before`、`begindocument`、`begindocument/end`、`enddocument`。开始阶段可以再登记结束操作。用户可用 `\NewHook` 声明字面名称，用 `\AddToHook` 和 `\AddToHookNext` 分别登记常规及一次性操作，在 `\UseHook` 处展开。一次性操作只在下一次调用时执行。暂不解析自定义标签顺序和任意宏包回调。
- `\aftergroup` 支持把单个命令或简单字符排到对应分组结束后。同组多个操作按登记顺序执行。`\afterassignment` 需要紧接显式宏定义或以 `\relax` 终止的简单寄存器赋值。`\edef` 和 `\xdef` 的无参数替换文本可以包含纯字面文字和以 `\noexpand` 或 `\unexpanded` 保护的命令。混合立即求值和受保护的控制序列会被拒绝。
- `runtime.json` 中 `recursive_macros` 列出探测时发现的递归调用，`delayed_actions` 给出各类延迟操作的准备数量。`macro_calls` 还会计入为未执行分支准备的调用，实际分支执行次数请看 `decisions` 的 `executions` 与 `sequence`。

## 深层递归、动态路径和本地宏包

下面的[样稿](examples/runtime-tex/deep.tex)在本地[文档类](examples/runtime-tex/qtreading.cls)中声明章节目录，主稿用带参宏拼出文件名，先检查文件是否存在，再引入[章节](examples/runtime-tex/chapters/observations.tex)。[宏包](examples/runtime-tex/qtrules.sty)提供文档钩子、评分规则和可选参数。运行前请先审阅三个附件，并在 Tectonic 缓存中准备好 etoolbox、xparse、xstring。

~~~sh
quilltrace tex-resolve examples/runtime-tex/deep.tex --include qtreading.cls --include qtrules.sty --include chapters/observations.tex --allow-engine --word --output deep-output
~~~

在生成的 PDF 和 Word 中，计数从 160 递减至零。两次读数得到 lower 和 upper，星号和普通调用分别输出 Flagged 和 Ordinary，省略审稿人姓名时输出 Anonymous。打开 `runtime.json` 可以核对 `macro_calls.countsteps` 的 161 次调用、`dynamic_paths` 里的文件名和 `package_commands` 里的宏声明类型。

### 路径如何取得授权

- `--include` 必须列出实际文件。程序只在这些已读入内存的文件中按源稿顺序解析名称，支持 `\input`、`\include`、`\subfile`、`\IfFileExists`、`\graphicspath`、`\includegraphics`、`\bibliography` 和 `\addbibresource` 的常见花括号形式。动态文件名必须对应一个已授权的输入。检查可选但缺失的附件时，请给 `\IfFileExists` 使用字面文件名。
- 可以拼接先前在顶层定义的字面量并调用带花括号参数的简单宏。显式设置整数值的计数器可以用 `\arabic{sample}` 或 `\number\value{sample}` 读取，支持顶层加减和递增。例如，`\setcounter{sample}{2}\input{run\arabic{sample}.tex}` 需要 `--include run2.tex`。不能用排版时才确定的页码选文件。
- 不解析由任意脚本、环境变量、目录遍历或外部网址构造的路径。文件名中不得使用绝对路径、上级目录或链接。禁用宏包、类和书目样式名称的动态拼接。路径子表达式最多嵌套 32 层，解析结果最多 512 字节。为避免误用，重复定义、分组内的局部定义和有条件的定义均不能提供路径分量。

### 宏包与条件

可以指定项目自己的 `.sty` 和 `.cls`。通过 `\documentclass`、`\LoadClass`、`\usepackage` 和 `\RequirePackage` 在顶层按顺序加载。本地宏包接受文件末尾的 `\endinput`，其余源码与主稿受相同检查。请避免提供与系统类或系统宏包同名的本地文件。

- etoolbox 支持 `\newrobustcmd` 系列和常用的布尔、列表、整数与尺寸测试，包括 `\ifboolexpr`、`\ifbool`、`\iftoggle`、`\ifnumcomp` 和 `\ifdimcomp`。
- xparse 的 `\NewDocumentCommand`、`\RenewDocumentCommand` 和 `\ProvideDocumentCommand` 支持以花括号传入的 `m`，首参可选 `O{默认值}`、`o` 或 `s` 之一。可用 `\IfBooleanTF`、`\IfNoValueTF` 和 `\IfValueTF` 选择分支。参数总数最多 9 个。暂不支持任意分隔符、参数处理器和多个可选参数。
- 还可使用 `\IfPackageLoadedTF`、`\IfClassLoadedTF` 等内核测试，以及 xstring 的 `\IfStrEq`、`\IfBeginWith`、`\IfEndWith` 等双分支命令。请给出完整的花括号参数。宏包和命令须由所用 TeX 环境提供。更改类别码、直接文件操作、复杂宏定义生成器和依赖安装脚本的包可能无法通过检查。

## 复核流程

1. 程序读取主稿及每个 `--include` 授权的文件，检查相对路径、文件类型、大小和受限指令。只把这些输入送入临时编译目录。可把 `--include` 重复多次，路径以主稿所在目录为准，使用正斜杠。
2. 先在临时目录中编译有边界保护的跟踪稿。首次跟踪成功后，才编译未修改的基准稿并在另一临时目录中独立跟踪第二次。三次使用同一时间参数和缓存。两份跟踪稿分别插入带随机标识的日志记录，收集最后一轮的执行结果。每次 Tectonic 构建本身可包含多轮排版。
3. 两次记录须一致。两份跟踪版与基准 PDF 的字节摘要也须相同。每个调用位置的完整分支序列和循环次数均需复现。超出可分解的调用或循环结构时，若同一位置产生不同选择，程序会停止。
4. 生成只保留实际分支的源稿，用现有工程流程解析其依赖，可选生成 Word。再用 Tectonic 编译冻结稿，验证 PDF 与基准的 SHA-256 一致。发布前重新读取获准的输入并核对摘要。输出目录须尚不存在，父目录须存在。

`decisions` 按文件名和源码位置排列。`source_bytes` 是原始 UTF-8 源文件的起始和结束偏移，包含起点、不包含终点。源码经过预展开时该值为 null，改看 `probe_bytes` 在插入日志之前的预展开文本中的位置。`prepared_sha256` 记录有变化的预展开文本摘要，`generated_names_in` 列出使用名称改写的文件，`macro_calls` 为预展开调用数量，`input_copies` 把副本名映射回原文件。二选一条件的 `choice` 为 0 表示成立，1 表示否则。`\ifcase` 从 0 为分支编号，最后的兜底分支也有编号。无 `\else` 的条件会补记空分支。外层条件未选中的内层条件为 `null`，`executions` 为 0。若源码位置未执行且无法确定它属于未选中的分支，则停止生成。`sequence` 按该位置执行次序列出所有选择，不同选择的 `choice` 记为 null。`loop` 记录每次进入循环时的实际迭代数，例如 `[4]` 表示一个循环共执行四轮。

## 与 Biber 一起使用

启用 `biber-refresh` 或 `biber-watch start` 的 `--rebuild --allow-engine` 时，书目快照会自动加入，生成 PDF 与 Word 后才切换版本。若要分别控制导入和构建，可按下例分步执行。

先依据[书目导入与更新说明](BIBER.md)把远程书目固定为本地快照。请将导入回执中的每个 `sources[].file` 作为 `--include` 参数传给 `tex-resolve`。例如，在包含本仓库[动态书目样稿](examples/remote-biber/runtime.tex)和对应 `pins.json` 的新目录中，仅对核实过的书目允许联网。

~~~sh
quilltrace biber-import runtime.tex --pins pins.json --output local.tex --allow-network
quilltrace tex-resolve local.tex --include qt-bib-1cbc26ff5153cc33fbd0f5c38a077b55489073445451c7618c0e605a45d093bc.bib --allow-engine --word --output frozen
~~~

本地构建沿用稿件流程的 BCF 校验、独立 Biber 工作目录以及受控的本地文献库映射。需要缓存了 biblatex 的 Tectonic 和兼容的 Biber。更新书目、修改正文、改变版式或切换 TeX 环境后，应从仍然保留条件的主稿重新生成新的目录。已经冻结的副本不会自动重算原始分支。需要书目更新后自动生成新 PDF 和 Word 时，参阅[书目更新说明](BIBER.md)。对于无动态条件的普通稿件，手动运行时可加 `--allow-static`，此选项仍需显式授权引擎且执行四次一致性验证。

## 支持范围与限制

- 识别 `\ifnum`、`\ifdim`、`\ifodd`、`\ifcase`、`\ifdefined`、`\ifcsname`、`\ifx`、`\unless`、显式 `\newif` 开关，以及若干模式、引擎和盒子测试。支持常见的绝对尺寸、裸寄存器、`\value{page}`、`\numexpr` 和 `\dimexpr` 表达式。请给表达式加上终止符 `\relax`。
- 也识别常用带花括号的 `\ifthenelse`、`\IfFileExists` 和部分 etoolbox 条件。判断值由真实引擎提供，Rust 需要能辨认操作数和分支边界。条件必须在单一文件内闭合，暂不支持任意参数语法、依赖排版结果选择文件、跨文件局部绑定或无界递归。普通循环需用尾部测试结束，如 `\ifnum\value{sample}<4\repeat`。无法在调用处展开的延迟执行、带副作用的分支、循环中反复调用同一子文件及改变符号含义的局部重定义可能被拒绝。
- 条件宏展开限制为 512 层、16384 次调用和累计 32 MiB。递归深度包含终止层和外层包装宏。例如，不经过包装宏的 511 次递减加上终止判断刚好占用 512 层。最多登记 4096 个文档钩子及分组、赋值延迟操作。每次普通循环至多 4096 轮，每次跟踪至多 65536 个事件。每个工程至多 128 个文件（含重复输入副本）、128 MiB、2048 个条件，常规条件嵌套限制为 48 层。处理递归调用时为展开后的条件保留至多 1024 层。接受小写扩展名 `.tex`、`.sty`、`.cls`、`.bib`、`.png`、`.jpg`、`.jpeg`、`.pdf`。本地文件名使用字母、数字、点、短横线、下划线或加号。未指定的系统样式和类从受信的本地引擎缓存读取。书目与源码单个至多 8 MiB，图件单个至多 64 MiB。每次外部工具调用限时 90 秒。
- 运行需要显式提供 `--allow-engine`。Tectonic 使用 `--untrusted --only-cached`，但 TeX 可以运行程序逻辑，临时目录与静态指令检查无法代替系统级隔离。请只处理已审核且可信的源稿、附件和宏包。原始 PDF 与冻结 PDF 的一致性只对本次构建环境和输入成立，不能证明论文内容正确或符合投稿规范。

## 本地测试

~~~sh
cargo test --locked --test tex_runtime -- --include-ignored
cargo test --locked --test live_bibliography -- --include-ignored
~~~

实际编译测试需要上述本机工具、对应 TeX 缓存和 `pdftotext`。书目联测将同一条虚构文献放入临时快照缓存，不访问网络。
