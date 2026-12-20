# 确认论文究竟增加了什么

把工作拆成一个问题、一项已知做法、一处有实际影响的缺口和一条能检验本文响应的证据。先找最接近的已发表工作。比较时对齐任务、材料、评估方法、资源和时间范围，再判断新增之处。

## 用三个问题划定边界

- **若去掉本工作，读者会少知道哪一件事？** 写清可复现的差异。样本、地点或应用对象的改变需要解释其为何改变了已有认识。
- **其他解释是否同样符合观察？** 例如新模型使用更长训练时间时，优势可能来自计算资源。缺少等预算对照时只陈述当前条件下的差异。
- **若观察方向相反，研究仍提供什么信息？** 说明精度、失败条件或测量范围，避免只围绕有利结果组织论文。

## 输出可复核的贡献表

使用贡献检查器时，将文件命名为 confirmed_contribution.md。下列四个二级标题各跟一张两列表，表头为 Field 和 Content。第一列使用对应英文键，第二列用稿件语言填写具体内容。缺失的证据要说明它限制了哪条结论。

| 二级标题 | 分行填写的 Field |
| --- | --- |
| Core Contribution | Main Statement、Contribution Type、Reviewer Payoff |
| Why This Contribution Is Needed | Field Problem、Specific Gap、Concrete Challenge、Prior Work |
| How This Paper Responds | Design Response、Evidence Required、Evidence Available、Evidence Missing |
| Claim Boundary | Strong Claims Allowed、Claims to Soften、Novelty Risk、Significance Risk |

```sh
lumathesis contribution-check audit --json
```

命令检查结构和内容完整性。由作者和研究人员核实贡献成立的依据。对“首次”“最佳”和“广泛适用”等词，分别核查检索时限、同条件比较范围和外部验证。证据不足时缩小描述对象，并保留有依据的结论。
