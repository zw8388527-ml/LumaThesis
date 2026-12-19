# 参考图、当前证据与交付图的对应关系

借鉴参考图时先确定允许使用的范围。记录来源、许可、图号和借鉴理由。将“用同一色标对齐多个面板”一类设计决定与原图的具体数据分开。对独立设计，说明为什么当前编码适合研究问题。

<a id="1.0"></a>
## 1.0 图件计划约定

绘制候选之前固定计划。约定标识为 quilltrace5.figure-reference-plan，schema_version 为 1.0，authority_table_version 为 quilltrace/references/figure-reference-mapping.md#1.0。external_action_authorized 必须为 false。图件记录本身不授予外部发布权限。

1. **确定范围。** 在 figure 中保存 figure_id、panel_ids 及制作者信息。scientific_story 中的 question、claim_boundary、intended_conclusion 和 hero_panel_id 分别与本次图件请求的科学问题、解释范围、预期结论和主面板对应。
2. **登记来源。** 独立设计使用 original_no_reference，reference_assets 为空并填写 original_design_rationale。使用参考图时选择 reference_guided。为每份参考材料记录原文、取用图件和预览各自的标识及 SHA-256。figure_reference_asset_ledger 所指文件的 artifacts 数组中，每项记录 artifact_id、相对 path 和文件 sha256。
3. **记录面板。** 在参考面板中登记 panel_id、bbox_normalized、layout_role、mark_type、encodings、visual_hierarchy、reading_order、transferable_features 和 prohibited_transfer。归一化矩形的宽高应大于零且四边不越界。禁止照搬的项目包含 data、values、labels、claims 和 wording。
4. **说明转换。** domain_mappings 中每行指定 current_panel_id、evidence_anchor_ids、data_bindings、semantic_transform 和 retained_differences。source_kind 使用 original_component 或 reference_panel。后者同时指向实际的 reference_id 和 reference_panel_id。覆盖全部现用面板及所有列明的参考图。说明保留的差异，例如参考图表示累计量，本稿显示每次测量的原始值。
5. **固定版本。** mapping_authority 使用真实的 principal_id、session_id、run_id、attestation_input_id 和 authority_kind。后一字段为 quilltrace_master。以上五个字段构成计算 provenance_sha256 的对象。整个计划计算 plan_sha256。图件请求的 reference_plan 保存相对 path 和相同 sha256。

计算对象摘要时移除对象本身的摘要字段。按 Rust 校验器的序列化规则，所有层级对象按键名排序、数组保留原顺序，输出紧凑 UTF-8 JSON 并附加一个换行符，再算小写十六进制 SHA-256。文件摘要直接使用文件字节。摘要只说明内容是否一致，实际来源和身份仍需独立核实。

## 选定成品后

final_mapping 指向 quilltrace5.figure-reference-mapping 记录及其 mapping_sha256。plan_binding 引用原计划。保留最初的问题、面板、来源、设计理由、对应关系和责任主体。内容改变时建立新计划，旧计划仍可查阅。

- assets 关联候选、选定图、实际交付图和可编辑源文件。选定图必须来自已有候选或当前图，与交付图及正文约定中的 publication_asset 摘要相同。
- 在真实输出上检查画布、坐标区和所有面板的透明或纯白背景。绑定渲染、区域、探测记录以及相应摘要。将参考与成品或候选与成品作并排展示。
- 由未参与制作的审核者查看实际图件、来源和预览。记录审阅者、制作者、已查看版本和检查结论。缺少检查时保留未完成状态。不要为通过工具而补写成功记录。

```sh
quilltrace figure-reference-check audit --phase planning --json
quilltrace figure-story-check audit --phase planning --json
quilltrace figure-reference-check audit --phase final --json
quilltrace figure-story-check audit --phase final --json
```

最终阶段要求 figure_body_contract.json 对应 quilltrace.figure.body。核对 visual_audit_manifest.json 中的图标签、final_paper/main.tex 中的实际引用和插图文件中的标签。注释掉的引用不能作为成品依据。
