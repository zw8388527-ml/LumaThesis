# 七种期刊的初投稿件预检

QuillTrace 把可重复核对的技术要求、建议和需作者判断的事项分开报告。内置资料针对普通研究论文初投，支持可分析的源稿与 PDF 投稿文件。IEEE Access 示例还要求上传相同的 TeX 主稿。七套资料共 137 条规则，含建议项和人工确认项。资料版本 `2026-12-17.1` 表示项目核对日期与修订号。期刊可能更新网页，正式打包前请重新核对对应稿件类型、投稿系统和模板。

## 直接运行

以下示例在仓库根目录执行。只安装了二进制程序时，第一条命令也能离线导出完整资料。导出前请为文件选择未使用的路径。

```sh
quilltrace publication-cycle venue-profile plos-one > my-profile.json
quilltrace publication-cycle profile-check my-profile.json --json
quilltrace publication-cycle rules-check my-profile.json examples/venues/paired.tex --json
quilltrace publication-cycle rules-check my-profile.json examples/venues/violations.md --json
```

[正例](examples/venues/paired.tex)使用虚构数据，展示了三个检查器都能读取的稿件结构。[反例](examples/venues/violations.md)在摘要中引用文献、调换章节并使用过多关键词。最后一条命令应返回 1。写作阶段通过只说明没有发现阻断该阶段的项目，不能据此投稿。

下面的[另一份虚构样稿](examples/venues/submission.tex)和[缺项样稿](examples/venues/incomplete.md)用于检查本版新增的四套规则。将 `jmlr` 依次替换为 `ieee-access`、`bioinformatics` 或 `pnas` 可分别核对。该演示稿使用标准 article 类，正式投稿前请换为期刊允许的格式并复核全部内容。

~~~sh
quilltrace publication-cycle venue-profile jmlr > journal.json
quilltrace publication-cycle rules-check journal.json examples/venues/submission.tex --json
quilltrace publication-cycle rules-check journal.json examples/venues/incomplete.md --json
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

资料只覆盖所列路径。若选择其他允许格式、图件上传方式、特殊文章或返修，请复制资料，按实际指南调整规则、来源定位和适用条件。每条规则保留依据的 URL、核查日和对应章节。建议项即使超出限值也只产生警告。共同作者、伦理、商业利益、数据与代码开放等事项由作者据实核定。

## 如何解读检查结果

- `details.rules` 记录规则编号、作用域、操作符、实测值、限值、来源和修复建议。`deferred_to_final` 表示等正式检查时再判定，`pending` 表示缺少可靠的机器结果。
- `characters_with_spaces` 计入普通空格，TeX 先提取文本并折叠连续空白。旧的 `character_count` 仍排除空白。短题支持 `\title[短题]{正题}`、`\shorttitle`、`\runningtitle`、JMLR 的 `\ShortHeadings{短题}{作者}` 或 Markdown 的 `Short title:` 行。若源稿没有短题，写作阶段暂缓，正式检查读取计划中的 `compliance_inputs.short_title`。
- 通俗总结用 `\section*{Author Summary}` 或同级 Markdown 标题。按下一节截断，并按英文词界计数。`section_order` 检查指定标题的相对次序，需人工复核是否紧邻。关键词可写为 `\keywords{...}`、`keywords` 或 `IEEEkeywords` 环境，以及 Markdown 的 `Keywords:` 行。支持逗号、分号、竖线和 TeX 的 `\sep`、`\and`。IEEE Access 如只在网站选择关键词，可在 `compliance_inputs.submission_keywords` 中写入不重复的字符串数组。若未提供数组，检查稿件标注的词条数。两处均缺失时，写作预检暂缓，正式检查阻止通过。
- PNAS 意义声明可用 `\significancestatement{...}` 或 `Significance Statement`、`Significance` 章节。ORCID 提醒仅检测与标识符外形相似的串。Bioinformatics 预检识别摘要中带冒号的 Motivation、Results、Availability and implementation、Contact、Supplementary information 标签以及 Markdown 的下一级标题。
- JMLR 的 `page_justification` 在正式检查时读取实际投稿 PDF 的页数，包含附录。超过 50 页时需在投稿信说明理由，由作者确认 `length-justification`。未达到触发条件时状态为 `not_applicable`。如果不能读取页数，该项会阻止正式通过。
- 静态扫描可识别常见 TeX 引文命令、编号引用、脚注、图表环境和插图标记。自定义宏、非标准章节名、Markdown 表格和数字方括号可能产生漏报或误报。引用总数依赖计划提供的文献库及内嵌条目，未使用的条目也可能计入。请同时检查实际 PDF。
- `package_pages` 通过 Poppler 的 `pdfinfo` 读取指定材料页数，缺少工具或不能读取会阻止要求此项的正式检查。`package_bytes` 以提交文件的实际长度为准，1 MB 按 1,000,000 字节计。文件头和摘要检查无法证明 PDF 与源稿的科学内容相同。

## 从预检到本地打包

1. 按实际论文修改导出的资料。对每个 `conditional` 材料填写 `applies` 或 `not_applicable`。需要多张独立图或多个附件时，为每份文件单独增加带唯一编号的要求，并核对允许扩展名和官方出处。内置示例保留 `unresolved` 以防未经核实直接打包。
2. 重跑 `profile-check` 和写作预检。按[投稿计划说明](JOURNAL.md)填写计划。带 `target.submission_stage` 的资料还需核对计划的 `target_name`、`target_profile_sha256`、`compliance_inputs.expanded_sha256` 和每个就绪文件的 `source_sha256`。展开哈希取自当前预检结果的 `details.expanded_sha256`，会随有效子稿件的内容变化而变化。
3. 核对稿件、PDF 和附件后记录验证回执。逐项阅读 `needs_author_confirmation` 的说明，获得真实确认后才在计划的 `author_confirmations` 中使用对应的 `confirmation_id` 作为 `id` 并填写 `confirmed`。保留已有的选刊、署名、声明和独家投稿确认要求。
4. 执行 `publication-cycle rules-check my-profile.json main.tex --phase final --plan plan.json --json`。修正阻断项后执行 `publication-cycle assemble my-profile.json plan.json local-bundle --json`。命令在本地重新校验并打包，不向期刊传输文件。

[集成测试](tests/venues.rs)展示可重复的正例、反例、正式检查和材料被改动后的拒绝流程。测试确认和空白页仅用于软件回归测试。
