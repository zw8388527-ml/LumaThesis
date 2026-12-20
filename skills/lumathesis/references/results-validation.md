# 结果、图表与解释的双向检查

从论文的一个主要数字开始。把展示值反算到原始计数，再从原始计数按文中方法算回展示值。记录单位、分母、排除、变换、舍入和版本。对同一批样本的多次观察，分别列出独立单位数与观测数。

## 逐行复核

在 results_validation.md 中使用以下列名。示例仅演示“总数”和“有完整观测的数量”如何区分。正式工作请替换为实际证据。

| Results Unit | Contribution Claim Tested | Result/Evidence | Allowed Interpretation |
| --- | --- | --- | --- |
| R001 | C001 完成率 | 演示表中 12 份记录有 9 份完成两次测量，9/12 = 75% | 仅说明这批记录的完成情况 |

单独核实图中误差线、文中区间、表内小数位及补充材料的样本量。分组结果与总体方向相反时检查各组权重和条件。缺失结果、零值和低于检测限的值分别标记。

## 对接科学证据记录

若需要结构化审核，保存 scientific_evidence_ledger.json。根对象的 records 按下表放置数组，每条记录有唯一 id。编号采用组别字母加三位数字。

| 数组 | 编号示例 | 需要追溯的内容 |
| --- | --- | --- |
| sources | S001 | 来源文件、版本及定位 |
| claims | C001 | text、boundary、source_ids 或 result_ids |
| numeric_facts | N001 | 原始读数、单位和变换 |
| methods | M001 | 分析步骤、模型假设 |
| outcomes | O001 | 结局定义和时间点 |
| results | R001 | claim_ids、method_ids、outcome_ids、conditions、uncertainty |

已复核记录用 verification_state 为 verified 并注明 verified_by。来自作者指定权威材料的记录用 user_authoritative，并给出 evidence_locator。计划中的结果不得混入最终稿。用于最终结论的主张标记 used_in_final 并提供 result_ids。实际准备好稿件后再将根对象 status 置为 manuscript_ready。

```sh
lumathesis results-validation-check audit --json
lumathesis scientific-evidence-check audit --phase planning --json
lumathesis scientific-evidence-check audit --phase final --json
```

发现数字失配时先停止引用相应结论，保留两个版本的来源，核实后重新检查所有引用位置。结构检查通过后仍需复核科学解释。
