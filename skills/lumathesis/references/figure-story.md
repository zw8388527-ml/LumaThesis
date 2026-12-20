# 用面板组织一次比较

先写出读者只看图应能回答的问题。如果要回答多个问题，按实际阅读顺序排列。将最直接决定主要结论的面板留在醒目位置。方法示意、条件核查和例外情况按它们对结果解释的贡献分配空间。

## 选择视觉表达

| 任务 | 可选图形 | 需要检查的误读 |
| --- | --- | --- |
| 比较两次测量 | 配对点、差值图 | 连线是否确实连接同一对象 |
| 比较变化趋势 | 真实横坐标上的折线 | 不等间隔、断档和时间顺序 |
| 显示两变量共同变化 | 散点图 | 点重合、分组混杂及离群观测 |
| 同时查阅多列数值 | 附数字的热图或表格 | 混合单位是否误用了同一色标 |
| 表达处理顺序 | 有向流程图 | 箭头代表顺序、数据流还是因果假设 |

## 保存图件请求

需要使用图件审核时，在 figure_requests.json 的 figures 数组中为每幅图分配唯一 figure_id。用 figure_kind 和 figure_role 说明类型和用途。数据图的 source_data 指向真实输入。使用以下字段保留判断依据。

- scientific_question 是读者的问题。claim 是正文中的主张。intended_conclusion 是可从展示读数得出的结论。claim_boundary 说明哪些范围或机制仍未证实。
- results_units 引用实际结果编号。hero_panel 指向 panels 数组中的主面板。每个面板填写 panel_id、role、question、evidence_anchor 和 intended_reading。
- caption 给出图注。label 使用稳定的稿件标签。reference_plan 关联[参考图计划](figure-reference-mapping.md)。修订时可指定 keep、redesign 或 create 表示选择。

## 最终回读

让未参与制图的读者根据图和图注指出独立单位、主要比较、方向和不确定性。出现两种合理解释时，修复概念、标记或图注。只有读者实际参与后才能记录独立复查。正文中为关键面板给出实质解释，避免只写“见图”。
