# 首轮返修中的文献问题

先将外审意见按原顺序编号。把一条含多个要求的长意见拆成可核查的小项，并保留父编号。将外部建议的题名、作者或 DOI 视为待核实线索。

## 分类与应对

- **缺少经典工作。** 找到原始定义及后续验证，说明本文继承和改变了什么。若仅能读到二手转述，标明引用层级。
- **遗漏最近对照。** 核对时间截止点、数据版本、测试协议和资源支持。可比时增加对照。条件不一致时给出叙述性比较及原因。
- **引文支持不足。** 回到原文的具体页、表和结局定义。来源只支持部分判断时拆句，删除无法成立的部分。
- **要求扩展范围。** 说明新增问题是否会改变研究目标、设计或分析授权。可以先补限定性讨论，待决定后再执行新增分析。

## 将审查意见落到文件

使用兼容审阅目录时，在 reviewer_comments_extracted.md 保留原意见及编号。response_matrix.md 每个编号对应一行，采用以下列名。

```text
| Comment ID | Reviewer | Original Comment | Issue Type | Required Action | Manuscript Change | Evidence | Response Draft | Status |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
```

在 response_letter.md 保留编号，说明理解、处理、位置和留存的限制。未采纳时提出可查的具体依据。把对应源文件和变更位置写入 revision_change_log.md。清理稿内的回复口吻。

```sh
quilltrace respond-check audit --json
```

使用结构化审稿轮次的项目可另运行 `quilltrace publication-cycle rebuttal-check round.json --json`。对照实际导出的稿件核对页码、引用顺序、字数和改动痕迹。文献更新改变了背景判断时，同时检查摘要及贡献表。
