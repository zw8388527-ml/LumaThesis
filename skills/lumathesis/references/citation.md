# 核对引文和来源

一句话可能包含两项不同的判断。将句子拆成可以分别核对的主张，检查每条引文实际支持的部分。多篇研究合用时，逐一判断对象、结局、比较条件和方向是否吻合。需要整合推断时标明推断由本文作者提出。

## 四项记录

1. **来源身份。** 记下标题、作者、年份、期刊、版本和持久标识。区分预印本、正式出版、更正与撤稿记录。相同 DOI 的不同链接只计一项来源。
2. **可读范围。** 标明读到元数据、摘要、全文还是补充材料。仅摘要可读时，避免引述摘要未给出的亚组数据和详细限制。
3. **语义支持。** 记录页码、表号、原文短语与适用条件。辨别数据来自原始研究还是综述转述。给出直接支持、有限支持、冲突或未核实的理由。
4. **正文落点。** 保存稿件版本、节、句子及引用键。若缩小范围后引文才适用，先改句子，再核对引文的位置。

## 使用本地工具

在 citation_support_bank.md 中准备 Markdown 表格。可使用下方列名，每项引文用途各占一行。Support Claim Sentence 中写出完整的可核查陈述，Reference 中提供可用的书目信息和标识。

```text
| Candidate ID | Source ID | Reference | Year | Support Claim Sentence | Source Channel | Locator | Limits |
| --- | --- | --- | --- | --- | --- | --- | --- |
```

```sh
lumathesis citation-bank-check audit/citation_support_bank.md --scope closed_corpus --json
lumathesis citation-verification-en audit/citation_support_bank.md --no-api --json
lumathesis citation-verification-zh audit --no-api --json
lumathesis citation-quality-audit audit --json
```

限定资料集可使用 closed_corpus。报告范围受限时不要推断全领域覆盖。只有明确允许向 Crossref 提交公开 DOI 或题名时才使用 --online 替换 --no-api。离线跳过、未命中、服务失败和记录冲突要分别说明。元数据匹配仍需查阅研究内容。

最后将正文引用键、书目、图源和补充说明逐一对照。转投或切换 CSL 样式后再次核对同年作者区分、排序和首尾引文。
