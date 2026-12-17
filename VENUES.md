# 三种期刊的初投稿件预检

QuillTrace 把可重复核对的技术要求、建议和需作者判断的事项分开报告。内置资料针对普通研究论文初投，采用可分析的源稿加 PDF 投稿文件这一条路径。资料版本 `2026-12-17.1` 表示项目核对日期与修订号。期刊可能更新网页，正式打包前请重新核对对应稿件类型、投稿系统和模板。

## 直接运行

以下示例在仓库根目录执行。只安装了二进制程序时，第一条命令也能离线导出完整资料。导出前请为文件选择未使用的路径。

```sh
quilltrace publication-cycle venue-profile plos-one > my-profile.json
quilltrace publication-cycle profile-check my-profile.json --json
quilltrace publication-cycle rules-check my-profile.json examples/venues/paired.tex --json
quilltrace publication-cycle rules-check my-profile.json examples/venues/violations.md --json
```

[正例](examples/venues/paired.tex)使用虚构数据，展示了三个检查器都能读取的稿件结构。[反例](examples/venues/violations.md)在摘要中引用文献、调换章节并使用过多关键词。最后一条命令应返回 1。写作阶段通过只说明没有发现阻断该阶段的项目，不能据此投稿。

## 选择资料

| 导出名称 | 机器检查举例 | 需作者复核的事项举例 |
| --- | --- | --- |
| [plos-one](examples/venues/plos-one.json) | 正题和短题分别最多 250、100 字符，摘要最多 300 词，检查文中嵌图标记、摘要引文、脚注及投稿信 PDF 一页限制 | 查看 [PLOS One 投稿指南](https://journals.plos.org/plosone/s/submission-guidelines) 与 [LaTeX 说明](https://journals.plos.org/plosone/s/latex)，初投时保留图注并单独提交图文件。核对连续行号、图表位置、Vancouver 引文和支持材料。 |
| [plos-computational-biology](examples/venues/plos-computational-biology.json) | 题名上限为 200 和 70 字符，摘要最多 300 词，检查摘要、作者通俗总结和引言的相对位置。总结要求 150 至 200 词 | [PLOS Computational Biology 投稿指南](https://journals.plos.org/ploscompbiol/s/submission-guidelines)允许初投将图与稿件合并。核对总结可读性、方法位置、代码许可及可获取性。初投稿件的脚注格式作为建议报告。 |
| [scientific-reports](examples/venues/scientific-reports.json) | 检查摘要引文、图和小标题，关键词至多 6 个，图表总数至多 8 个，合并稿按 3,000,000 字节预检。核对 Data Availability 和 Additional Information 标题。题名 20 词、摘要 200 词和参考文献 60 项作为建议 | [Scientific Reports 投稿指南](https://www.nature.com/srep/author-instructions/submission-guidelines)及[初投清单](https://www.nature.com/documents/srep-checklist-for-initial-submissions.pdf)对声明的排列方式有不同描述。顺序按初投清单提示，作者须复核声明内容、图例、表格可编辑性、作者贡献及系统信息。 |

资料只覆盖所列路径。若选择其他允许格式、图件上传方式、特殊文章或返修，请复制资料，按实际指南调整规则、来源定位和适用条件。每条规则保留依据的 URL、核查日和对应章节。建议项即使超出限值也只产生警告。共同作者、伦理、商业利益、数据与代码开放等事项由作者据实核定。

## 如何解读检查结果

- `details.rules` 记录规则编号、作用域、操作符、实测值、限值、来源和修复建议。`deferred_to_final` 表示等正式检查时再判定，`pending` 表示缺少可靠的机器结果。
- `characters_with_spaces` 计入普通空格，TeX 先提取文本并折叠连续空白。旧的 `character_count` 仍排除空白。短题支持 `\title[短题]{正题}`、`\shorttitle`、`\runningtitle` 或 Markdown 的 `Short title:` 行。若源稿没有短题，写作阶段暂缓，正式检查读取计划中的 `compliance_inputs.short_title`。
- 通俗总结用 `\section*{Author Summary}` 或同级 Markdown 标题。按下一节截断，并按英文词界计数。`section_order` 检查指定标题的相对次序，需人工复核是否紧邻。关键词支持逗号或分号分隔的 `\keywords{...}` 以及 Markdown 的 `Keywords:` 行。
- 静态扫描可识别常见 TeX 引文命令、编号引用、脚注、图表环境和插图标记。自定义宏、非标准章节名、Markdown 表格和数字方括号可能产生漏报或误报。引用总数依赖计划提供的文献库及内嵌条目，未使用的条目也可能计入。请同时检查实际 PDF。
- `package_pages` 通过 Poppler 的 `pdfinfo` 读取指定材料页数，缺少工具或不能读取会阻止要求此项的正式检查。`package_bytes` 以提交文件的实际长度为准。文件头和摘要检查无法证明 PDF 与源稿的科学内容相同。

## 从预检到本地打包

1. 按实际论文修改导出的资料。对每个 `conditional` 材料填写 `applies` 或 `not_applicable`。需要多张独立图或多个附件时，为每份文件单独增加带唯一编号的要求，并核对允许扩展名和官方出处。内置示例保留 `unresolved` 以防未经核实直接打包。
2. 重跑 `profile-check` 和写作预检。按[投稿计划说明](JOURNAL.md)填写计划。带 `target.submission_stage` 的资料还需核对计划的 `target_name`、`target_profile_sha256`、`compliance_inputs.expanded_sha256` 和每个就绪文件的 `source_sha256`。展开哈希取自当前预检结果的 `details.expanded_sha256`，会随有效子稿件的内容变化而变化。
3. 核对稿件、PDF 和附件后记录验证回执。逐项阅读 `needs_author_confirmation` 的说明，获得真实确认后才在计划的 `author_confirmations` 中使用对应的 `confirmation_id` 作为 `id` 并填写 `confirmed`。保留已有的选刊、署名、声明和独家投稿确认要求。
4. 执行 `publication-cycle rules-check my-profile.json main.tex --phase final --plan plan.json --json`。修正阻断项后执行 `publication-cycle assemble my-profile.json plan.json local-bundle --json`。命令在本地重新校验并打包，不向期刊传输文件。

[集成测试](tests/venues.rs)展示可重复的正例、反例、正式检查和材料被改动后的拒绝流程。测试确认和空白页仅用于软件回归测试。
