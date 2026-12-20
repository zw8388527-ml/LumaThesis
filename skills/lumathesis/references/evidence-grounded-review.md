# 让审阅意见可以重查

好意见允许作者自己重现问题。例如在方法中定位“按站点配对”，在表 2 中查实两组记录数量不同，再找出哪些站点未进入比较。具体建议可以是报告配对规则、排除原因、完整配对数及缺失影响。未核实前不要断言计算方式错误。

## 记录文件

在 evidence_review.json 中遵循[审阅数据约定](contracts/evidence-review.schema.json)。schema_version 使用 1.0。每次审阅指定 review_id，记录实际 policy 和 literature_scope。manuscript 中填写供审阅的 path 与对应文件原始字节的 SHA-256，使用小写十六进制。

| 字段 | 记录方式 |
| --- | --- |
| tool_receipts | 每项操作有唯一 receipt_id、action、status 和 usage。阅读记录给出 target_locator。文献搜索记录 query 和 provider |
| reviewers | 每人有独立 reviewer_id，说明 persona_id、role、independent_pass 及本次审阅的 receipt_id |
| findings | 每项使用唯一 finding_id，指向实际 reviewer_id 和 tool_receipt_ids，填写 criterion、summary、recommendation、severity、confidence 与 disposition |
| synthesis | 用 status 和 blocker_finding_ids 表达当前是否仍有实质问题 |

为每项意见填写 paper_evidence。用 quote、figure、table 或 equation 标识内容，给出 locator、短引文 quote 和与供审稿一致的 source_sha256。位置应含可以查找的坐标，例如 line 42、Table 3 或 图 2。页码变化时同时保留章节名或对象标签。

若意见称某项信息缺失，用 absence_scan 记录 search_scope、search_terms、receipt_id、定位和文件摘要。换同义词、缩写及补充材料交叉查询。把结论限定为“在所查范围未找到”。

## 外部证据

每条 external_evidence 写明 provider、query 和 status。取得记录时给出 record_id 或 url，说明读到了哪一部分。paper_search 操作未命中使用 no_hit 和 result_count 为零。检索失败使用 provider_failure 并保留具体 error。无法取得用量时将 usage.telemetry_status 填为 unavailable，避免把缺失计成零消耗。

开放检索中的 novelty、baseline、positioning、historical_context 和 citation_coverage 如果没有找回可核实的外部记录，只能使用非重大等级和 advisory 处置。论文内部可直接核对的缺陷可另行记录。

## 优先级与复核

- CRITICAL 表示主要判断可能失效，MAJOR 表示需要实质修正或补充证据。未解决的两类问题使用 open 或 needs_author，列入阻断清单。
- MINOR 涉及局部修正，OBSERVATION 用于有限建议。confidence 在 0 到 1 之间，另用文字说明不确定之处。
- resolved 要指出复查过的修订位置。dismissed 需说明为何原意见不成立。未清除的阻断项使用 BLOCKED。PASS 的清单为空。

```sh
lumathesis evidence-grounded-review validate audit/evidence_review.json --manuscript draft.md --json
```

先检查 ok 和 errors，随后查看 synthesis。内容完整且可追踪的 BLOCKED 记录也能通过结构检查。单独回到稿件验证引文含义、数值以及修订效果。

作者提供真实的后续审阅记录后，可以用 calibrate 比较遗漏和误报。跨稿件归纳时保留各稿件的差异，避免将一位审稿人的偏好当作通用标准。
