# 二十一种期刊的初投稿件预检

LumaThesis 把可重复核对的技术要求、建议和需作者判断的事项分开报告。内置资料针对下表列出的初投路径，支持可分析的源稿。大部分示例使用 PDF 主稿，IEEE Access 要求同时提供相同的 TeX 主稿，ApJL 和 RNAAS 选择 TeX 源稿路径，JOSS 选择 Markdown 与独立文献库。二十一套资料共 405 条规则，其中 148 条可由程序核验、74 条为建议、183 条需作者确认。资料版本如 `2026-12-17.1` 表示项目核对日期与修订号。期刊可能更新网页，正式打包前请重新核对对应稿件类型、投稿系统和模板。

## 直接运行

以下示例在仓库根目录执行。只安装了二进制程序时，第一条命令也能离线导出完整资料。导出前请为文件选择未使用的路径。

```sh
lumathesis publication-cycle venue-profile plos-one > my-profile.json
lumathesis publication-cycle profile-check my-profile.json --json
lumathesis publication-cycle rules-check my-profile.json examples/venues/paired.tex --json
lumathesis publication-cycle rules-check my-profile.json examples/venues/violations.md --json
```

[正例](examples/venues/paired.tex)使用虚构数据，展示了三个检查器都能读取的稿件结构。[反例](examples/venues/violations.md)在摘要中引用文献、调换章节并使用过多关键词。最后一条命令应返回 1。写作阶段通过只说明没有发现阻断该阶段的项目，不能据此投稿。

下面的[另一份虚构样稿](examples/venues/submission.tex)和[缺项样稿](examples/venues/incomplete.md)用于检查四套规则。将 `jmlr` 依次替换为 `ieee-access`、`bioinformatics` 或 `pnas` 可分别核对。该演示稿使用标准 article 类，正式投稿前请换为期刊允许的格式并复核全部内容。

~~~sh
lumathesis publication-cycle venue-profile jmlr > journal.json
lumathesis publication-cycle rules-check journal.json examples/venues/submission.tex --json
lumathesis publication-cycle rules-check journal.json examples/venues/incomplete.md --json
~~~

[跨学科示例](examples/venues/disciplines.tex)用相同的虚构数字演示 GRL、ApJL、Nucleic Acids Research 与 Nature Communications 预检。此稿只演示不同预检器如何识别字段，内容和模板都不能直接用于投稿。可将下方的 `grl` 换成表内任一新增名称。

~~~sh
lumathesis publication-cycle venue-profile grl > letter.json
lumathesis publication-cycle rules-check letter.json examples/venues/disciplines.tex --json
lumathesis publication-cycle rules-check letter.json examples/venues/incomplete.md --json
~~~

下列命令可以直接使用仓库中的规则文件。[时间差示例](examples/venues/letters.tex)同时用于两本物理期刊和一本医学信息学期刊，展示写作阶段的差异。正式投稿前应按目标期刊调整稿件和模板。[天文学示例](examples/venues/astronomy.tex)做源稿检查时无需安装期刊类，实际排版参见 [A&A 9.4 编译说明](AANDA.md)。[软件论文示例](examples/venues/paper.md)使用[虚构的引用条目](examples/venues/paper.bib)，特意保留了篇幅不足的提醒。

~~~sh
lumathesis publication-cycle rules-check examples/venues/prl.json examples/venues/letters.tex --json
lumathesis publication-cycle rules-check examples/venues/prb.json examples/venues/letters.tex --json
lumathesis publication-cycle rules-check examples/venues/jamia-open.json examples/venues/letters.tex --json
lumathesis publication-cycle rules-check examples/venues/aanda.json examples/venues/astronomy.tex --json
lumathesis publication-cycle rules-check examples/venues/joss.json examples/venues/paper.md --json
~~~

[光照记录样稿](examples/venues/notes.tex)用四条虚构读数演示不同领域的结构检查。稿件以 article 类排版，默认不加行号，便于展示 RNAAS 与 Conservation Physiology 对行号的不同要求。[统计软件样稿](examples/venues/statistics.tex)使用 JSS 命令。实际投稿请按学科、文章类型和期刊模板修改正文与声明。把任一示例源文件换成 [incomplete.md](examples/venues/incomplete.md) 可观察缺少摘要时的阻断报告。

~~~sh
lumathesis publication-cycle rules-check examples/venues/rnaas.json examples/venues/notes.tex --json
lumathesis publication-cycle rules-check examples/venues/biogeosciences.json examples/venues/notes.tex --json
lumathesis publication-cycle rules-check examples/venues/plos-medicine.json examples/venues/notes.tex --json
lumathesis publication-cycle rules-check examples/venues/conservation-physiology.json examples/venues/notes.tex --json
lumathesis publication-cycle rules-check examples/venues/jss.json examples/venues/statistics.tex --json
~~~

## 选择资料

| 导出名称 | 机器检查举例 | 需作者复核的事项举例 |
| --- | --- | --- |
| [plos-one](examples/venues/plos-one.json) | 正题和短题分别最多 250、100 字符，摘要最多 300 词，检查文中嵌图标记、摘要引文、脚注及投稿信 PDF 一页限制 | 查看 [PLOS One 投稿指南](https://journals.plos.org/plosone/s/submission-guidelines) 与 [LaTeX 说明](https://journals.plos.org/plosone/s/latex)，初投时保留图注并单独提交图文件。核对连续行号、图表位置、Vancouver 引文和支持材料。 |
| [plos-computational-biology](examples/venues/plos-computational-biology.json) | 题名上限为 200 和 70 字符，摘要最多 300 词，检查摘要、作者通俗总结和引言的相对位置。总结要求 150 至 200 词 | [PLOS Computational Biology 投稿指南](https://journals.plos.org/ploscompbiol/s/submission-guidelines)允许初投将图与稿件合并。核对总结可读性、方法位置、代码许可及可获取性。初投稿件的脚注格式作为建议报告。 |
| [scientific-reports](examples/venues/scientific-reports.json) | 检查摘要引文、图和小标题，关键词至多 6 个，图表总数至多 8 个，合并稿按 3,000,000 字节预检。核对 Data Availability 和 Additional Information 标题。题名 20 词、摘要 200 词和参考文献 60 项作为建议 | [Scientific Reports 投稿指南](https://www.nature.com/srep/author-instructions/submission-guidelines)及[初投清单](https://www.nature.com/documents/srep-checklist-for-initial-submissions.pdf)对声明的排列方式有不同描述。顺序按初投清单提示，作者须复核声明内容、图例、表格可编辑性、作者贡献及系统信息。 |
| [ieee-access](examples/venues/ieee-access.json) | Research Article。检查 3 至 10 个关键词、TeX 主稿及 PDF 分别不超过 40 MB、适用的视频不超过 100 MB。少于 20 页以及作者简介在参考文献后作为建议 | 按 [IEEE Access 清单](https://ieeeaccess.ieee.org/authors/submission-guidelines/)核实专用模板、两份文件的全部内容、所有作者的简介、ORCID、语法检查与 AI 使用声明。示例选择单一 TeX 主文件及 PDF，不能用 IEEEtran 草稿替代 IEEE Access 模板。 |
| [jmlr](examples/venues/jmlr.json) | 常规论文。摘要最多 200 词，短题最多 50 字符，关键词恰好 5 个，单份主稿 PDF 小于 5 MB。超过 35 页提醒，超过 50 页要求确认投稿信说明了理由 | 核对 [JMLR 作者信息](https://jmlr.org/author-info.html)及[排版要求](https://www.jmlr.org/format/format.html)。先前发表过相关成果时应披露、说明差异并提供相应附件。投稿信核对利益冲突、共同作者同意、候选编辑和审稿人。 |
| [bioinformatics](examples/venues/bioinformatics.json) | Original Paper。检查结构化摘要的五项标签和顺序、建议的 150 词摘要长度、数据可用性标题，以及套用期刊模板后建议的 7 页上限 | [Oxford Bioinformatics 指南](https://academic.oup.com/bioinformatics/pages/author-guidelines)允许初投格式灵活，摘要结构与页数只作提醒。作者须核实数据可用性声明、软件和数据归档、资助以及投稿信中的适用性说明。 |
| [pnas](examples/venues/pnas.json) | Research Report 直接投稿。摘要最多 250 词，意义声明 1 至 120 词，至少 3 个关键词。题名少于 135 字符、ORCID 标记、章节顺序和 PDF 页数作为提示 | [PNAS 初投要求](https://www.pnas.org/author-center/submitting-your-manuscript)允许灵活版式。作者须按实际出版版式核实 12 页上限，复核意义声明的可读性、论文分类、作者信息、数据共享、候选专家与利益冲突。 |
| [grl](examples/venues/grl.json) | Geophysical Research Letters 研究快报。摘要不足 150 词，1 至 3 条要点，每条最多 140 字符，通俗摘要最多 200 词，关键词至多 6 个。检查 Open Research 标题与投稿系统的 12 个出版单位上限 | 依照 [AGU 初投清单](https://www.agu.org/publications/authors/journals/submission-checklists)与[正文及图形指南](https://www.agu.org/publications/authors/journals/text-graphics-requirements)复核出版单位、通信作者 ORCID、候选审稿人、仓储引用与未发表文献。清单建议三条要点，正文指南允许一至三条。 |
| [apjl](examples/venues/apjl.json) | The Astrophysical Journal Letters，单匿名审稿的 TeX 路径。短题至多 44 字符。提示行号、250 词摘要、3,500 词正文、图表合计 5 项和单图 9 个面板 | [期刊说明](https://journals.aas.org/the-astrophysical-journal-letters/)允许编辑酌情考虑超长稿件。[AAS 写作指南](https://journals.aas.org/manuscript-preparation/)和[投稿清单](https://journals.aas.org/pre-submission-checklist-for-aas-journal-authors/)的摘要边界措辞不同，建议少于 250 词。核实最终 PDF 行号、图件、同层目录的全部源码及附件。 |
| [nucleic-acids-research](examples/venues/nucleic-acids-research.json) | 常规研究论文，排除数据库和网络服务器专刊。检查单段摘要至多 200 词、摘要网址与引文标记、Data Availability 标题，以及单独图形摘要的上传名 | 依据 [NAR 投稿指南](https://academic.oup.com/nar/pages/author-guidelines)核实横向图形摘要的原创性、5∶2 比例及最小尺寸 127 × 50 毫米、数据访问、利益声明、补充资料和候选审稿人。 |
| [nature-communications](examples/venues/nature-communications.json) | Article 图文合并初投 PDF 至多 30 MB。按简明指南提示 15 词题名、约 150 词摘要、5,000 词正文、3,000 词方法、图表合计 10 项和 70 条参考文献 | 核对[当前投稿说明](https://www.nature.com/ncomms/submit/how-to-submit)中作者贡献、利益声明、图表及附件要求。[简明指南](https://www.nature.com/documents/ncomms-submission-guide.pdf)给出的长度用于提示，投稿前须按最新文章类型复核投稿信和篇幅。 |
| [prl](examples/venues/prl.json) | Physical Review Letters 的普通 Letter，正文折算上限 3,750 词。按 [APS 格式说明](https://journals.aps.org/authors/style-basics)提示单段摘要、编号引用、陈列公式及表格 | 按 [PRL 作者指南](https://journals.aps.org/prl/authors)准备约 100 词的编辑说明，核实研究的重要性与普遍兴趣。End Matter 位于文献后，最多两页，独立于正文计量。豁免需联系编辑。 |
| [prb](examples/venues/prb.json) | Physical Review B 的 Letter 折算上限 4,500 词。共用 [APS 计量指南](https://journals.aps.org/authors/length-guide)检查公式、图和表的单栏或跨栏占用 | [PRB 投稿要求](https://journals.aps.org/prb/authors)要求说明选择快报形式的理由。核对联合投稿、数据和 AI 使用声明。此资料不适用于 Regular Article，不能套用 PRL 的 End Matter 额度。 |
| [aanda](examples/venues/aanda.json) | Astronomy & Astrophysics 常规论文直传 PDF 路径。检查一参数或五参数摘要、300 词上限、摘要引文、至多 6 个关键词及直传文件至多 50 MB | 查阅 [A&A 作者指南](https://www.aanda.org/doc_journal/instructions/aadoc.pdf)第 3.2 节和第 4 节，复核受控关键词表、英文表达、模板和首面信息。文件超限时另行核查大文件通道。 |
| [jamia-open](examples/venues/jamia-open.json) | JAMIA Open 的 Research and Applications，使用 LaTeX 编译的 PDF。摘要至多 250 词且无引文，关键词至多 5 个，图至多 6 幅，表至多 4 张。提示五项摘要标签、4,000 词正文与 200 词通俗摘要 | 按 [JAMIA Open 投稿要求](https://academic.oup.com/jamiaopen/pages/general_instructions)核实标题页词数、各图独立文件和替代文字、可编辑表格、相关论文及声明。通俗摘要初投为建议，返修需提供。 |
| [joss](examples/venues/joss.json) | Journal of Open Source Software 的 Markdown 路径。检查开头的元数据标记、面向非专业读者的 Summary、软件论文各项标题、本地打包文件命名。750 至 1,750 词为篇幅提醒 | 按 [JOSS 论文格式](https://joss.readthedocs.io/en/latest/paper.html)和[评审标准](https://joss.readthedocs.io/en/latest/review_criteria.html)检查完整 YAML、设计取舍、研究影响和 AI 使用披露。作者另需核实真实公开仓库、许可、测试和文档。 |
| [rnaas](examples/venues/rnaas.json) | Research Notes of the AAS 的 TeX 路径。核算 1,500 词总额度，检查图表合计最多一项及不使用行号的要求。提示摘要预留 150 词 | [RNAAS 写作指南](https://journals.aas.org/research-note-preparation-guidelines)说明 Notes 由编辑审核，不经过同行评审。作者需核实实际词数、图和题注能否排在同一页、长表数据、作者发文量和校对。 |
| [biogeosciences](examples/venues/biogeosciences.json) | 研究论文，单栏竖版 PDF。正文小标题最多三级，检查上传短摘要的 500 字符限额和段落列表。主稿与适用的补充材料分别最多 50 MB。提醒重复标签、含空白的标签及脚注 | 按 [Biogeosciences 投稿说明](https://www.biogeosciences.net/submission.html)检查连续页码、行号、字体嵌入、图表位置、作者贡献、利益声明和数据仓储标识。 |
| [jss](examples/venues/jss.json) | Journal of Statistical Software 的 Article 直传路径。检测 jss 类及专属字段，要求主稿 PDF、软件源码和复现材料。每份直传文件不超过 50 MB | 按 [JSS 作者指南](https://www.jstatsoft.org/authors)和[排版要求](https://www.jstatsoft.org/style)核实 pdfLaTeX 编译、许可证、源码格式和全部结果的复现情况。文件过大时查看期刊允许的下载说明与链接方案。 |
| [plos-medicine](examples/venues/plos-medicine.json) | 研究论文，宽松格式初投。选择合并主稿 PDF 与单独投稿信。提示正题 200 字符、短题 70 字符、摘要三部分、推荐 300 词、返修上限 500 词及章节层级 | [PLOS Medicine 指南](https://journals.plos.org/plosmedicine/s/submission-guidelines)明确区分初投、进入同行评审的补充资料和返修格式。核对完整作者名单、图件与附件、伦理及注册事项。上述返修格式只作提醒。 |
| [conservation-physiology](examples/venues/conservation-physiology.json) | Research Article 合并 PDF 初投。提示行号标记，预查返修时约 50 词的通俗摘要、至多 300 词的单段英文摘要、3 至 10 个关键词及各节顺序 | [Conservation Physiology 初投说明](https://academic.oup.com/conphys/pages/General_Instructions)要求英文、图件可供评阅、连续行号和独立补充文件。行号可能由模板或其他工具生成，正式阶段由作者核对实际文档。 |

资料只覆盖所列路径。若选择其他允许格式、图件上传方式、特殊文章或返修，请复制资料，按实际指南调整规则、来源定位和适用条件。每条规则保留依据的 URL、核查日和对应章节。建议项即使超出限值也只产生警告。共同作者、伦理、商业利益、数据与代码开放等事项由作者据实核定。

## 如何解读检查结果

- `details.rules` 记录规则编号、作用域、操作符、实测值、限值、来源和修复建议。`deferred_to_final` 表示等正式检查时再判定，`pending` 表示缺少可靠的机器结果。
- `characters_with_spaces` 计入普通空格，TeX 先提取文本并折叠连续空白。旧的 `character_count` 仍排除空白。短题支持 `\title[短题]{正题}`、`\shorttitle`、`\runningtitle`、JMLR 的 `\ShortHeadings{短题}{作者}` 或 Markdown 的 `Short title:` 行。若源稿没有短题，写作阶段暂缓，正式检查读取计划中的 `compliance_inputs.short_title`。
- 通俗总结用 `\section*{Author Summary}` 或同级 Markdown 标题。按下一节截断，并按英文词界计数。`section_order` 检查指定标题的相对次序，需人工复核是否紧邻。关键词可写为 `\keywords{...}`、`keywords` 或 `IEEEkeywords` 环境，以及 Markdown 的 `Keywords:` 行。支持逗号、分号、竖线和 TeX 的 `\sep`、`\and`。IEEE Access 如只在网站选择关键词，可在 `compliance_inputs.submission_keywords` 中写入不重复的字符串数组。若未提供数组，检查稿件标注的词条数。两处均缺失时，写作预检暂缓，正式检查阻止通过。
- PNAS 意义声明可用 `\significancestatement{...}` 或 `Significance Statement`、`Significance` 章节。ORCID 提醒仅检测与标识符外形相似的串。Bioinformatics 预检识别摘要中带冒号的 Motivation、Results、Availability and implementation、Contact、Supplementary information 标签以及 Markdown 的下一级标题。
- JMLR 的 `page_justification` 在正式检查时读取实际投稿 PDF 的页数，包含附录。超过 50 页时需在投稿信说明理由，由作者确认 `length-justification`。未达到触发条件时状态为 `not_applicable`。如果不能读取页数，该项会阻止正式通过。
- 静态扫描可识别常见 TeX 引文命令、编号引用、脚注、图表环境和插图标记。自定义宏、非标准章节名、Markdown 表格和数字方括号可能产生漏报或误报。引用总数依赖计划提供的文献库及内嵌条目，未使用的条目也可能计入。请同时检查实际 PDF。
- `package_pages` 通过 Poppler 的 `pdfinfo` 读取指定材料页数，缺少工具或不能读取会阻止要求此项的正式检查。`package_bytes` 以提交文件的实际长度为准，1 MB 按 1,000,000 字节计。文件头和摘要检查无法证明 PDF 与源稿的科学内容相同。

## 特定期刊的字段与边界

- GRL 的 `keypoints` 环境使用 `\item`。Markdown 在 `Key Points` 标题下使用项目列表。最长要点按空白归一后的 Unicode 字符数计算。通俗摘要的标题是 `Plain Language Summary`，与其他刊物的 `Author Summary` 分开计算。
- GRL 的出版单位由核实过的投稿系统计数计算。把下方对象放入计划的 `compliance_inputs.publication_counts`。词数为正整数，图数和表数为非负整数。每 500 词计一个单位，每张图和每张表各计一个单位，保留小数。示例正好 12 个单位，多 1 词就会超限。未提供时写作检查暂缓，正式检查阻断。作者须按照 AGU 的范围核实输入，包括图注、表注与附录，排除参考文献等项目。

~~~json
{"words":4500,"figures":2,"tables":1}
~~~

- ApJL 检查 `linenumbers` 类选项或命令，识别 `deluxetable`、`deluxetable*` 和常见图表。在单个 figure 环境中，`\plottwo` 计两个面板，`\plotone`、`\fig`、`\leftfig`、`\rightfig`、`\includegraphics` 各计一个。合并图片仍需目视检查。正文估计可能计入致谢、附录和方法。Markdown 无法核实行号和面板时会报告建议待查。
- NAR 图形摘要的材料编号为 `graphical`。正式检查核对打包后的文件名，例如 `graphical_abstract.pdf`。若本地文件名不同，可在该项设置 `output_name`。文件名预检不检查图片内容。摘要网址检测识别 HTTP、HTTPS 或 www 前缀，段落由空行或 TeX 的 `\par` 划分。
- Nature Communications 示例的合并 PDF 以实际上传字节数检查。方法字数估计读取 `Methods` 或 `Materials and Methods`，在下一个同级节结束。多文件工程先展开已知依赖。涉及运行时条件的稿件请先使用[运行时解析](RUNTIME_TEX.md)保存实际分支，再核验相应副本。

### 物理快报的篇幅折算

在计划的 `compliance_inputs.aps_counts` 中填写下面的对象。输入适用于 PRL 和 PRB 的 Letter。纯文本词数需要人工按 [APS 指南](https://journals.aps.org/authors/length-guide)核定。计入正文、图表题注及正文脚注，排除作者脚注、前置信息、致谢及文献。公式按陈列行数计算。图的宽和高使用相同单位，`columns` 填 1 或 2。没有相应项目时也要填写 0 或空数组。缺少整组数据时写作检查暂缓，正式检查阻断。畸形输入不会被当作零占用。

~~~json
{
  "text_words": 3000,
  "single_equation_rows": 1,
  "double_equation_rows": 1,
  "figures": [
    {"columns": 1, "width": 2, "height": 1},
    {"columns": 2, "width": 2, "height": 1}
  ],
  "tables": [{"columns": 1, "lines": 1}, {"columns": 2, "lines": 1}]
}
~~~

单栏和跨栏公式每行分别折算 16、32 词。设宽高比为 `r`，两种图分别计 `150/r + 20` 和 `600/r + 40`。设表格行数为 `n`，两种表分别计 `13 + 6.5n` 和 `26 + 13n`。样例合计 3,541.5 词，保留小数与上限比较。预检只复算填写的参数，需人工核对最终排版。

### 天文、医学信息学与软件论文

- A&A 接受 `\abstract{一段文字}` 或 `\abstract{背景}{目标}{方法}{结果}{结论}`。后者须保留五对花括号，首尾可留空。检查全部参数中的词数和引用。关键词可用 `\and` 或两侧留白的短横线、双短横线及半字线分隔，词内连字符不拆分。[A&A 9.4 模板](https://www.overleaf.com/latex/templates/astronomy-and-astrophysics-template/ngdddtchkbcg)建议在 `\author` 内以 `\and` 分开各位作者，用 `\corrauth` 标识通讯作者，用 `\email` 提供其他作者的电邮地址。预检仅报告作者栏中的通讯地址标记数及疑似 ORCID 标记数，身份由投稿系统核验。使用 `longauth` 时对照[长作者样稿](examples/venues/astronomy-longauth.tex)复核首面和文献之后的完整署名与机构列表。
- JAMIA Open 检查 Objectives、Materials and Methods、Results、Discussion、Conclusion 五个摘要标签及其顺序。用冒号标明标签，或为 Markdown 摘要添加下一级标题。通俗摘要使用 Lay Summary 标题。正文计数、标签顺序和章节识别仅作提示。表格和图像需在原文件及投稿系统中逐项复核。
- JOSS 选择 `paper.md` 配合 `paper.bib` 的单层目录。摘要使用 Summary 标题。需列明需求、领域现状、软件设计、影响和 AI 使用披露等章节，即使没有用到 AI 也要说明。检查器仅识别开头 YAML 中的 `title`、`authors`、`affiliations` 和 `bibliography: paper.bib` 标记。字段请写在行首，题名写在一行并避免反引号。不会执行 YAML 指令或读取其中指定的路径。检查器跳过元数据与代码块中的伪标题。请用官方工具检查完整 YAML、参考文献与排版。系统不会把本地材料提交到期刊或代码托管服务。

### 研究简报、上传摘要和统计软件

**RNAAS 的总词数**由人工复核的七部分相加。下面的示例正好 1,500 词，放入计划的 `compliance_inputs.rnaas_counts` 中。题名、摘要、正文须为正整数。其他部分不存在时填写零。表内文字不计，图表题注、文献和致谢计入，不能将同一词同时计入两项。缺少明细时写作阶段暂缓，正式阶段阻止通过。正文估计无法替代最终词数，投稿时以编辑部计量为准。

~~~json
{"title":8,"abstract":100,"text":1300,"headings":15,"captions":42,"acknowledgements":5,"references":30}
~~~

**Biogeosciences 的短摘要**用于在线表单，独立于论文摘要。把准备粘贴的英文字符串放在 `compliance_inputs.short_summary` 中。去掉首尾空白后按 Unicode 字符统计，保留内部空格。空行区分段落，常见项目符号和编号列表会触发提示。空串、多段、超过 500 字符或检测到列表会阻止正式通过。实际表单计数可能有差异。TeX 标题层级从 `\section` 计为一级，Markdown 从两个井号计为一级。标签预检识别 `\label` 中的空值、重复值或含空白的值，仍需复核交叉引用。

**JSS 的样稿**使用[官方 Article 模板](https://www.jstatsoft.org/public/journals/1/jss-article-tex.zip)的 `\title`、`\Abstract`、`\Keywords` 和 `\Address`，区分大小写。题名和关键词含 TeX 标记时，请复核 `\Plaintitle`、`\Plainkeywords`。正式打包的材料编号为 `paper`、`software` 和 `replication`。检查器核对文件、摘要和大小，不运行软件或解压复现包。资料中的扩展名只是本地示例，按实际软件及官方上传选项调整。虚构样稿已用官方 3.6 版类文件在 Ubuntu 中以 pdfLaTeX 禁用 shell escape 连续编译两轮。投稿前请另行验证实际稿件与复现包。

A&A 与 JSS 源稿静态预检无需在本地安装期刊类。若稿件目录恰有同名类文件，相关资料只将以下精确版本识别为已核对的外部样式。A&A 9.4 采用[编译说明](AANDA.md)列出的哈希，JSS 3.6（2026-04-28）采用 `jss.cls` 的 SHA-256 `2be72971ed31651bd67fa1faef9f492b81aec1786bb039689176ed279a66cca7`。比对前统一 CRLF 换行，报告的 `details.tex_inputs` 保留实际字节摘要。原版 A&A 类旁的 `linenoaa.sty` 若存在也须匹配。未识别的类文件仍按本地依赖扫描，遇到不支持的动态条件可能中止。静态检查无法代替实际编译及对正式上传文件的核对。

## 从预检到本地打包

1. 按实际论文修改导出的资料。对每个 `conditional` 材料填写 `applies` 或 `not_applicable`。需要多张独立图或多个附件时，为每份文件单独增加带唯一编号的要求，并核对允许扩展名和官方出处。内置示例保留 `unresolved` 以防未经核实直接打包。
2. 重跑 `profile-check` 和写作预检。按[投稿计划说明](JOURNAL.md)填写计划。带 `target.submission_stage` 的资料还需核对计划的 `target_name`、`target_profile_sha256`、`compliance_inputs.expanded_sha256` 和每个就绪文件的 `source_sha256`。展开哈希取自当前预检结果的 `details.expanded_sha256`，会随有效子稿件的内容变化而变化。
3. 核对稿件、PDF 和附件后记录验证回执。逐项阅读 `needs_author_confirmation` 的说明，获得真实确认后才在计划的 `author_confirmations` 中使用对应的 `confirmation_id` 作为 `id` 并填写 `confirmed`。保留已有的选刊、署名、声明和独家投稿确认要求。
4. 执行 `publication-cycle rules-check my-profile.json main.tex --phase final --plan plan.json --json`。修正阻断项后执行 `publication-cycle assemble my-profile.json plan.json local-bundle --json`。命令在本地重新校验并打包，不向期刊传输文件。

[集成测试](tests/venues.rs)展示可重复的正例、反例、正式检查和材料被改动后的拒绝流程。测试确认和空白页仅用于软件回归测试。
