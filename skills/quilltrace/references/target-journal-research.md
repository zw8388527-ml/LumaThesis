# 核实目标期刊与投稿规则

先确认完整刊名、分刊、栏目、文章类型、初投或返修阶段、匿名方式和目标读者。若仍在选刊，比较范围符合程度、研究设计与文章类型匹配、开放要求、可能费用和作者限制。把可核实的政策与对编辑偏好的判断分开。

## 记录依据

优先阅读该类型的官方作者指南、正式模板和对应投稿系统说明。每一项要求记录网址、具体栏目或段落、核查日期、适用条件、计量方式、例外和是否强制。模板与网页冲突时保存双方证据，查适用版本和阶段。无法解决时将问题明确交还作者或编辑部。

缺少在线访问时可根据作者提供的材料和已有资料预检，说明核实范围与日期。内置规则为使用时点的本地副本。准备正式投稿时应重新核实可能变更的要求。

## 使用 QuillTrace 资料

```sh
quilltrace publication-cycle venue-profile plos-one
quilltrace publication-cycle profile-check profile.json --json
quilltrace publication-cycle rules-check profile.json main.tex --phase writing --json
```

第一条命令输出一个示例刊物资料。根据目标选择对应刊物，将输出保存到新的 profile.json 后核实内容。检查 target、sources、format、five_part_preferences 及 package_requirements 的来源关联。compliance.coverage 应覆盖标题、摘要、正文、图、表、文献、附件、必备章节和必备材料。已知要求写入相应规则，不适用项给出原因，待定项留作阻断项。

对字数、非空白字符、页数、图表数分别按官方口径计算。明确参考文献、图注、脚注和补充文件是否计入。强制要求与编辑建议分别汇报。需要人工判断的内容在作者确认前保留未完成状态。

## 转投

保留原期刊资料及原稿。逐项列出新要求造成的文稿、附件、署名页和回复变化。重新核对保密条件、访问权限和声明。对新读者调整篇幅与解释时，保留科学结论的范围。完成后按[交付流程](build.md)重新生成并检查。
