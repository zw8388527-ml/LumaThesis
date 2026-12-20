---
name: lumathesis-study
description: 整理科研材料，阅读文献，制定分析方案，核查实测结果及论文贡献。Use for literature synthesis, study design, analysis and claim validation.
---

# LumaThesis 研究

从一个足以改变论文判断的问题开始。用一句话写清要比较的对象、条件、观测单位、主要指标及何种差异有实际意义。查阅[研究记录](../lumathesis/references/research.md)选择适合材料的路线。

## 把问题变成可复核的证据

1. **材料清点。** 区分原始记录、派生表、图像、文献和作者判断。核对文件内部的版本、单位、重复记录和缺失说明。只拿到汇总表时，注明哪些量无法从中还原。
2. **文献检索。** 按允许使用的资料范围查找最接近的比较和最有力的反例。记录查询、日期、入选理由、可读范围和页码。按[引文核验](../lumathesis/references/citation.md)分开处理来源身份和内容支持。
3. **分析。** 先写出输入列、分母和比较方向。新研究参阅[完整研究设计](../lumathesis/references/research-full-cycle.md)。已有结果至少复算一个影响主要结论的数字，检查它在换分母、换比较组或计入遗漏记录后是否改变含义。
4. **限定义。** 为关键结果写一条最强可支持的陈述，另写一条现有资料无法区分的替代解释。用[贡献判断](../lumathesis/references/contribution.md)和[结果核对](../lumathesis/references/results-validation.md)决定摘要允许使用的措辞。

若数据恰为同一观察单位在两种条件下的一一配对记录，可以使用下列命令。先确认标识唯一、成对完整、单位一致，评估配对差值的分布及配对间独立性。

```sh
lumathesis study pairs.csv --id sample --before initial --after repeat --output-dir audit --json
```

差值方向为 repeat 减 initial。描述数据的来源、样本量、量级、估计不确定性和适用限制。未执行的检验或未来实验在计划中使用将来时。交付可复算的输入说明、结果表和可直接写入稿件的有限结论。
