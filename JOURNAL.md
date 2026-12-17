# 期刊规则、投稿材料与返修

`quilltrace publication-cycle` 在本地核对期刊要求、稿件与投稿材料。也可以使用 `publication_cycle` 别名。期刊网站的内容、来源是否官方和作者确认的真实性需要人工核实。命令不访问期刊网站，不发送稿件，不接受费用或许可。

## 从写作预检到打包

```sh
quilltrace publication-cycle profile-check profile.json --json --write
quilltrace publication-cycle rules-check profile.json main.tex --phase writing --write
quilltrace publication-cycle rules-check profile.json main.tex --phase final --plan plan.json --rendered-pdf main.pdf --write
quilltrace publication-cycle assemble profile.json plan.json local-bundle --json
```

直接命令默认打印 Markdown，使用 `--json` 输出机器可读结果。审计通过返回 0，报告存在阻断项返回 1。检查命令可加 `--write` 将报告写入输入合同所在目录。期刊预检和正式检查分别写入 `journal_rules_precheck`、`journal_rules_final_preflight` 两组 JSON 与 Markdown 文件。

### 目标资料

`profile.json` 使用上游 1.0 版目标资料格式。[集成测试](tests/journal.rs) 中的 `profile()` 和 `initialize()` 包含完整可运行样本，使用虚构期刊。

- `target` 记录名称、稿件类型和调研日期。`sources` 记录唯一编号、权威级别、HTTP(S) 地址和核查日期，至少一项标记为 `official`。
- `format`、五个 `five_part_preferences` 部分和所有 `package_requirements` 均须填写有效的 `source_ids`。每项材料需给出适用条件、允许扩展名和复用策略。
- `compliance.coverage` 逐一覆盖标题、摘要、正文、图、表、参考文献、附件、必备章节、必备材料。每个领域都需给出官方来源及定位。`known` 需要对应结构化规则，`not_applicable` 需要理由，`pending` 阻止通过。
- `compliance.rules` 支持字数、非空白字符数、页数、数量上限、必备章节、所需材料和作者确认。旧式 `format` 上限必须与结构化规则一致。每条结果保留实测值、限值、单位、来源、来源定位、处理建议和是否阻断。建议性规则只会发出警告。

### 实测范围

支持 UTF-8 的 TeX、Markdown 与纯文本。TeX 识别带星号、可选参数和嵌套花括号的命令，以及摘要命令、环境与摘要章节。正文统计剔除摘要、图表环境及内嵌参考文献。请把 BibTeX 文件列入 `compliance_inputs.bibliography_paths`。检查器静态展开主文件目录内的 \input、\include 和 \subfile，按实际引用次数统计，并记录每个子文件的 SHA-256。子文件路径以主文件目录为准，不能使用上级目录、动态文件名或循环引用。合计读取的 TeX 文本限 32 MiB，最多展开 4096 次、嵌套 32 层。上传 TeX 源稿时，子文件需列为经审核的材料并保留相对路径，打包器不会擅自添加文件。宏执行、图片资源完整性与真实排版请在[工程构建](TEX.md)中另行核对。

英文单词数使用 Unicode 单词边界，连续中文可能只计一个词。中文篇幅宜使用 `character_count`。Markdown 的表格数沿用上游按竖线行数折半估算的约定。章节识别依赖标题标记。Word 支持打包时提取可见文字并排查占位符，字数规则仍需可分析的源稿。页数检查使用 PATH 中的 Poppler `pdfinfo`。缺少工具、缺少 PDF 或 PDF 无法解析时，强制页数规则会阻止通过。

### 投稿计划

计划中的相对路径以计划文件所在目录为基准。`project_root` 限定材料及输出范围。`target_profile_sha256` 是目标资料原始字节的 SHA-256。`compliance_inputs.manuscript_path` 指定当前源稿，页数规则另需 `rendered_pdf_path`。写作阶段推迟附件、所需材料和作者确认，正式阶段需要 `--plan`。打包会重新执行正式检查。

材料清单 `items` 将 `requirement_id` 对应到 `source_path` 和可选的 `output_name`。每个就绪项都需要至少一条含路径及 SHA-256 的 `validation_receipts`。作者须确认选刊、署名与顺序、声明和独家投稿。旧目标词通过 `forbidden_target_terms` 指定。发现失效回执、未处理占位符、旧目标词、越界路径或 Windows 保留名称均会阻止打包。ZIP 内部的目录分隔符使用正斜杠。

请使用新的空目录。成功后 `upload/` 和 `submission_bundle.zip` 只包含上传材料。档案哈希、计划及目标快照、正式规则报告和清单另存于目录内。阻断时不会产生可上传 ZIP。JSON 输入限 8 MiB，稿件和单份文献库限 32 MiB，单项材料限 128 MiB，待打包材料合计限 256 MiB。保留快照时请留意作者隐私。

## 返修与转投

```sh
quilltrace publication-cycle rebuttal-check review_round.json --write
quilltrace publication-cycle rebuttal-render review_round.json revision-2
quilltrace publication-cycle transfer-plan original.json destination.json transfer_request.json transfer-1
```

返修检查审稿原件回执、历史轮次、评论原文哈希、作者意图、证据引用、已核实的修改位置及最终回复。大修或拒稿后重投需要五项复核全部通过并附有效回执。渲染后可查看回复信、评论摘录、回复矩阵和修改日志。转投检查作者偏好、候选对比、适配结论、原稿与贡献确认回执，并列出格式、五部分叙述和材料的差异。转投计划通过后仍需重新制作和检查投稿包。

## 集成方式

- `publication-cycle describe` 输出本地 JSON 接口。使用 `publication-cycle invoke request.json` 调用上游 1.0 版 `paperspine.publication-cycle.invoke-request`。支持 `profile_check`、`assemble`、`rebuttal_check`、`rebuttal_render`、`transfer_plan`，返回输入及产物回执。嵌套合同只能使用相同或更小的项目范围。
- 只读 MCP 工具 `paperspine_audit_journal` 接收任务标识和 `paper/` 下的资料、稿件及可选计划、PDF 路径，使用 `phase` 切换写作预检和正式检查。
- 旧任务的 `paperspine5_publication_cycle` 继续使用原有就绪条件和 Web 确认流程。打包需要已确认的当前稿件，源稿哈希须匹配。所有接口都保持 `external_action_authorized=false`。
