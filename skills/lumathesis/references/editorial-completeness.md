# 检查稿件和投稿材料是否齐备

先按目标刊物、文章类型和本次阶段列出需要准备的文件。初投、返修和接收后的要求可能不同。对每一项标出负责确认的人、实际文件、版本、格式、适用条件和待核实内容。

## 作者与声明

依次核对作者顺序、姓名拼写、机构对应、通讯方式、作者贡献和署名批准。资金、利益冲突、伦理审批及同意情况、数据及代码可用性和 AI 使用披露由作者提供或确认。资料缺失时列为待确认，不能推断“无”。

如项目使用 submission_metadata.json，将以下键写在 fields 对象中。

| 类别 | 键 |
| --- | --- |
| 基本资料 | title、authors、affiliations、corresponding_author |
| 研究责任 | funding、conflicts、ethics、author_contributions |
| 复现和披露 | data_availability、code_availability、ai_use_disclosure |

已提供内容使用 state 为 provided 并填写 value。确实不适用时使用 not_applicable，按匿名要求隐藏时使用 blinded，两种情况都写明 reason。需单独提供给编辑部的实名信息另存。

```sh
lumathesis metadata-readiness-check audit --json
```

## 正文与附件

- 抽查摘要中每项数量和主要结论。核对正文、图表、附录与补充材料的编号、顺序和链接。
- 对每份附件找到正文中的引用位置。检查数据字典、变量单位、文件格式、代码说明、访问条件和第三方授权。
- 投稿信应准确写明文章类型、适配理由和作者确认过的声明。逐项检查旧刊名和不适用的模板段落。
- 返修时另核对外审原文、逐条回复、清洁稿、标记稿和补充分析，确保几份文件针对同一修订版。

交接给作者时把可上传文件、内部审核材料和仍待确认事项分组。不要替作者作独家投稿、署名或费用承诺。
