# 确定审阅范围与分工

根据可能改变结论的风险分配审阅精力。先记录读到的稿件版本、图表版本、可用材料、目标刊物、能否查外部文献和截止条件。快速意见可以直接标出问题和证据。需要可复核的正式记录时再准备完整计划。

## 生成计划

将配置放在工作目录 audit 的 quilltrace_config.json。以下示例限定为独立审核用户提供的资料，禁止外部检索。按实际授权和可用人员选择。

```json
{
  "review_policy": "strict",
  "literature_scope": "closed_corpus",
  "review_budget": {"max_search_queries": 0}
}
```

```sh
quilltrace evidence-grounded-review plan audit --manuscript draft.md
```

在 audit/review_prompts/review_plan.json 核对稿件摘要、实际选择的角色和预算。计划本身不会派出审阅人或访问数据库。内置[角色说明](reviewer-persona-registry.json)列出各角色应回答的问题。项目可以在审核目录提供自己的 reviewer_persona_registry.json。

## 两种方式

- **balanced** 适合常规修改。编辑先判断主要风险。对争议结论、陌生方法、文献空缺或复杂图表再组织专项复核。自查时清楚标出实际执行者。
- **strict** 需要 methods、contribution 和 clarity 三个独立审阅角色，分别检查方法与复算、贡献与对照、表达与图表。使用同一版本，独立完成各自的记录，之后才合并。选择的所有审阅者都要满足独立性要求。人员不足时说明尚未完成严格审阅，并交付已有的初步发现。

closed_corpus 只对给定材料负责。open_literature 可在授权范围内进行外部检索，保存日期、提供方、准确查询式和命中状态。预算耗尽或服务不可用时，记录受影响的问题与待补证据。

## 合并顺序

先处理会改变主要结果的问题，再处理影响复现、表述范围和可读性的问题。对相互冲突的意见，逐条还原双方引用的原文、条件和可检验预测。将尚缺的决定性交叉检查单列。评分均值不能解决证据矛盾。

新一轮开始时重读源稿和回复信。保留旧发现编号并记录解决证据。只有实际复核过的新版本才能关闭问题。记录格式见[证据审阅](evidence-grounded-review.md)。
