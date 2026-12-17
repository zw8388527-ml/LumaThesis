# 期刊规则、投稿材料与返修

`quilltrace publication-cycle` 在本地核对期刊要求、稿件与投稿材料。也可以使用 `publication_cycle` 别名。期刊网站的内容、来源是否官方和作者确认的真实性需要人工核实。命令不访问期刊网站，不发送稿件，不接受费用或许可。

## 选用期刊资料

[期刊初投规范](VENUES.md)提供 PRL、PRB Letters、A&A、JAMIA Open、JOSS、GRL、ApJL、Nucleic Acids Research、Nature Communications、IEEE Access、JMLR、Bioinformatics、PNAS、PLOS One、PLOS Computational Biology 和 Scientific Reports 的分刊资料和示例。运行 `quilltrace publication-cycle venue-profile plos-one` 查看内置 JSON，或以 `examples/venues/plos-one.json` 为资料检查自己的稿件。资料中的来源、适用阶段和人工复核项需要结合实际稿件核实。

## 从写作预检到打包

```sh
quilltrace publication-cycle profile-check profile.json --json --write
quilltrace publication-cycle rules-check profile.json main.tex --phase writing --write
quilltrace publication-cycle rules-check profile.json main.tex --phase final --plan plan.json --rendered-pdf main.pdf --write
quilltrace publication-cycle assemble profile.json plan.json local-bundle --json
```

直接命令默认打印 Markdown，使用 `--json` 输出机器可读结果。审计通过返回 0，报告存在阻断项返回 1。检查命令可加 `--write` 将报告写入输入合同所在目录。期刊预检和正式检查分别写入 `journal_rules_precheck`、`journal_rules_final_preflight` 两组 JSON 与 Markdown 文件。

### 目标资料

`profile.json` 使用上游 1.0 版目标资料格式。[集成测试](tests/journal.rs) 中的 `profile()` 和 `initialize()` 包含完整可运行样本，使用虚构期刊。

- `target` 记录名称、稿件类型和调研日期。`sources` 记录唯一编号、权威级别、HTTP(S) 地址和核查日期，至少一项标记为 `official`。
- `format`、五个 `five_part_preferences` 部分和所有 `package_requirements` 均须填写有效的 `source_ids`。每项材料需给出适用条件、允许扩展名和复用策略。
- `compliance.coverage` 逐一覆盖标题、摘要、正文、图、表、参考文献、附件、必备章节、必备材料。每个领域都需给出官方来源及定位。`known` 需要对应结构化规则，`not_applicable` 需要理由，`pending` 阻止通过。
- `compliance.rules` 支持字数、非空白字符数、页数、数量上限、必备章节、所需材料和作者确认。旧式 `format` 上限必须与结构化规则一致。每条结果保留实测值、限值、单位、来源、来源定位、处理建议和是否阻断。建议性规则只会发出警告。

### 实测范围

支持 UTF-8 的 TeX、Markdown 与纯文本。TeX 识别带星号、可选参数和嵌套花括号的命令，以及摘要命令、环境与摘要章节。正文统计剔除摘要、图表环境及内嵌参考文献。请把 BibTeX 文件列入 `compliance_inputs.bibliography_paths`。检查器静态展开主文件目录内的 \input、\include 和 \subfile，按实际引用次数统计，并记录每个子文件的 SHA-256。子文件路径以主文件目录为准，可以使用可静态求值的本地路径宏。不能使用上级目录、无法解析的动态文件名或循环引用。合计读取的 TeX 文本限 32 MiB，最多展开 4096 次、嵌套 32 层。上传 TeX 源稿时，子文件需列为经审核的材料并保留相对路径，打包器不会擅自添加文件。宏执行、图片资源完整性与真实排版请在[工程构建](TEX.md)中另行核对。

英文单词数使用 Unicode 单词边界，连续中文可能只计一个词。中文篇幅宜使用 `character_count`。Markdown 的表格数沿用上游按竖线行数折半估算的约定。章节识别依赖标题标记。Word 支持打包时提取可见文字并排查占位符，字数规则仍需可分析的源稿。页数检查使用 PATH 中的 Poppler `pdfinfo`。缺少工具、缺少 PDF 或 PDF 无法解析时，强制页数规则会阻止通过。

### 投稿计划

计划中的相对路径以计划文件所在目录为基准。`project_root` 限定材料及输出范围。`target_profile_sha256` 是目标资料原始字节的 SHA-256。`compliance_inputs.manuscript_path` 指定当前源稿，页数规则另需 `rendered_pdf_path`。写作阶段推迟附件、所需材料和作者确认，正式阶段需要 `--plan`。打包会重新执行正式检查。

材料清单 `items` 将 `requirement_id` 对应到 `source_path` 和可选的 `output_name`。每个就绪项都需要至少一条含路径及 SHA-256 的 `validation_receipts`。作者须确认选刊、署名与顺序、声明和独家投稿。旧目标词通过 `forbidden_target_terms` 指定。发现失效回执、未处理占位符、旧目标词、越界路径或 Windows 保留名称均会阻止打包。ZIP 内部的目录分隔符使用正斜杠。

请使用新的空目录。成功后 `upload/` 和 `submission_bundle.zip` 只包含上传材料。档案哈希、计划及目标快照、正式规则报告和清单另存于目录内。阻断时不会产生可上传 ZIP。JSON 输入限 8 MiB，稿件和单份文献库限 32 MiB，单项材料限 128 MiB，待打包材料合计限 256 MiB。保留快照时请留意作者隐私。

## 返修与转投

```sh
quilltrace publication-cycle rebuttal-check review_round.json --write
quilltrace publication-cycle rebuttal-render review_round.json revision-2
quilltrace publication-cycle transfer-plan original.json destination.json transfer_request.json transfer-1
```

返修检查审稿原件回执、历史轮次、评论原文哈希、作者意图、证据引用、已核实的修改位置及最终回复。大修或拒稿后重投需要五项复核全部通过并附有效回执。渲染后可查看回复信、评论摘录、回复矩阵和修改日志。转投检查作者偏好、候选对比、适配结论、原稿与贡献确认回执，并列出格式、五部分叙述和材料的差异。转投计划通过后仍需重新制作和检查投稿包。

## 集成方式

- `publication-cycle describe` 输出本地 JSON 接口。使用 `publication-cycle invoke request.json` 调用上游 1.0 版 `paperspine.publication-cycle.invoke-request`。支持 `profile_check`、`assemble`、`rebuttal_check`、`rebuttal_render`、`transfer_plan`，返回输入及产物回执。嵌套合同只能使用相同或更小的项目范围。
- 只读 MCP 工具 `paperspine_audit_journal` 接收任务标识和 `paper/` 下的资料、稿件及可选计划、PDF 路径，使用 `phase` 切换写作预检和正式检查。
- 旧任务的 `paperspine5_publication_cycle` 继续使用原有就绪条件和 Web 确认流程。打包需要已确认的当前稿件，源稿哈希须匹配。所有接口都保持 `external_action_authorized=false`。



## 依据期刊类文件排版

`publication-cycle layout` 把 TeX 稿件嵌入本地适配器，保留原件，在新目录写出 `main.tex`、依赖文件及 `layout_receipt.json`。在临时目录重读并检查生成的稿件，通过后才写出。下面的命令在仓库根目录执行。

```sh
quilltrace publication-cycle layout examples/journal/ieee.json examples/journal/pilot.tex draft-ieee --json
quilltrace publication-cycle layout-check examples/journal/ieee.json draft-ieee/main.tex --receipt draft-ieee/layout_receipt.json --json
```

### 示例的适用范围

[示例目录](examples/journal/) 内的 `.in` 是 QuillTrace 编写的 TeX 适配器，`pilot.tex` 和 `refs.bib` 使用虚构测试材料。这里不分发出版社的类文件或官方投稿模板。下表的参考版本来自 2026-12-17 核对的 CTAN 发布信息或本地 TeX 类文件标识。每个示例都标为 `draft`。示例中的结构、字号、关键词区间等为演示选择，不能作为任意刊物的投稿政策。

| 适配器 | 排版差异 | 来源及参考版本 |
|---|---|---|
| `ieee.json` | journal 双栏，10 pt，IEEEkeywords，IEEEtran 文献样式 | [IEEEtran 1.8b](https://ctan.org/pkg/ieeetran) |
| `elsevier.json` | 12 pt 预印本，frontmatter，keyword 环境和 `\sep`，elsarticle-num | [elsarticle 3.5](https://ctan.org/pkg/elsarticle) |
| `acm.json` | acmsmall 单栏，nonacm 演示模式，摘要与关键词先于标题生成，ACM-Reference-Format | [acmart 2.22](https://ctan.org/pkg/acmart) |
| `reading.json` | 通用 A4 单栏，10 pt，1.25 行距，plain 文献样式 | [LaTeX 标准类](https://ctan.org/pkg/latex-base)中的 article 1.4n |

`version` 表示适配器参考的类版本。安装的 TeX 分发版可能提供不同版本。核对编译日志中的 `Document Class` 和生成的实际页面后再判断是否适用。未提供 `.cls`、`.bst` 时由本机 TeX 环境负责解析。命令不会自动联网、安装或执行这些文件。源稿结构检查通过也不代表视觉排版已获批准，回执保留 `rendered_layout_verified=false`。

### 自定义规则

1. 从目标期刊的当前作者说明与适用稿件类型确定模板，记录版本、网址、核查日期及依据所在位置。复制一个示例 JSON，修改 `name`、`version`、`source_url`、`source_locator`、`checked_at` 与 `rules`。自行核实匿名要求、论文类型、许可和用途。
2. 把模板副本改为使用 `{{qt:preamble}}`、`{{qt:title}}`、`{{qt:author}}`、`{{qt:abstract}}`、`{{qt:keywords}}`、`{{qt:body}}` 六个插槽，每个恰好一次。启用 `anonymous` 时去除作者插槽。匿名检查只检测常见身份命令，致谢、正文、图像及文件元数据仍需人工复核。
3. 在 `template` 中记录相对路径 `path` 和 SHA-256 `sha256`。可在 `assets` 数组中以相同方式固定获准使用的本地 cls、sty、bst、cfg、def、clo 文件。仅 `.in` 允许 Windows CRLF 还原为 LF 后校验，其余资产均核对实际字节。资产路径限定在配置所在目录内。变更文件后请重新核对版本与哈希。
4. 源稿使用单一 `\documentclass`、`\title`、`\author`、`abstract` 环境、逗号分隔的 `\keywords` 和文档正文。转换替换原类及文献样式，保留其余导言区、正文、图表和引用。外部图片请写明相对路径与扩展名。多作者自定义宏、特殊标题页、复杂分隔符及自定义浮动环境需要按目标类人工适配。
5. 用 `layout-check` 核对输出。提供 `--receipt` 会额外比对上次排版的配置、模板、主稿和依赖文件哈希。审计只能确认源文件结构与本地证据的一致性，无法从哈希证明某个作者或出版社的身份。

`rules.document_class` 和 `class_options` 明确限定文档类和选项。可用 `columns`、`font_size_pt` 检查显式栏数与字号，`margin_mm` 检查 geometry 声明的统一毫米边距，`line_spread` 检查 `\linespread`。类文件内置的隐含版式应通过实际编译核对。还可配置必需和禁用的宏包、章节顺序、摘要标签顺序、关键词格式和数量、图表题注位置、文献样式。启用 `require_citations` 要求文中至少一个引文并逐项核对 BibTeX 键。

将完整布局对象放入期刊资料的 `format.layout`，现有 `profile-check`、`rules-check`、MCP 期刊审计和 `assemble` 将共用检查。正式阶段须采用经核实的 `purpose=submission` 配置，并在 `format.source_ids` 引用与 `source_url` 一致的官方说明。打包 TeX 时必须在获准材料中逐项列入所需文件，输出相对路径和哈希都要与检查时一致。

### 核对最终编译日志

0.6.0 的 IEEE 样稿在加载类之前启用 T1 编码和罗马字族的粗体系列，使用 [PSNFSS](https://ctan.org/pkg/psnfss) 的 Times 度量。实测 PDF 内嵌 Nimbus Roman 正体、粗体与粗斜体。该样例需要可用的 T1 Times 字体及支持 `\DeclareFontSeriesDefault` 的 LaTeX。Elsevier 示例使用 etoolbox，仅在首页样式中去掉完整宽度页脚盒子后多余的空格，保留期刊名和日期。没有改动出版社的类文件或放宽溢出阈值。

以下命令在仓库根目录运行。请先准备本地 Tectonic 缓存。将 ieee 替换为 elsevier 可检查另一份稿件。

~~~sh
quilltrace publication-cycle layout examples/journal/ieee.json examples/journal/pilot.tex checked-ieee --json
tectonic --untrusted --only-cached --keep-logs checked-ieee/main.tex
quilltrace publication-cycle layout-check examples/journal/ieee.json checked-ieee/main.tex --receipt checked-ieee/layout_receipt.json --tex-log checked-ieee/main.log --json
pdffonts checked-ieee/main.pdf
~~~

`--tex-log` 接受最后一轮编译的 UTF-8 日志，限制为 16 MiB。核对日志中的文档类、与稿件同名的输出记录，报告字体警告、缺字、盒子溢出、未解析的引用和引擎错误。松散的盒子列为提醒。JSON 记录日志哈希和最多 40 个问题行号。单独的日志无法证实该 PDF 与源文件的对应关系，仍需检查页面和嵌入字体。

本次样稿使用 Tectonic 0.17.0，实际加载 IEEEtran 1.8b、elsarticle 3.3、acmart 1.83 和 article 1.4n。四个示例均完成 PDF 编译和文本回读，ACM 示例表格在第二页。用 `cargo test --locked --test layout_rendering -- --include-ignored` 可运行 IEEE、Elsevier 的实际编译测试，另需 Poppler 的 pdffonts 与 pdftotext。

通过 MCP 操作时，`paperspine_layout_journal` 在任务的 `paper/journal-layouts/` 下生成独立草稿，`paperspine_check_journal_layout` 可携带 `receipt` 复查。输入的配置与主稿均须位于该任务 `paper/` 下。
