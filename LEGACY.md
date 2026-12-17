# 旧版论文目录检查

这些命令直接读取 [上游旧版脚本](https://github.com/WUBING2023/PaperSpine/tree/fc38fab29c0f744c601fa41a07bd665c8ca8b4be/src/scripts) 使用的文件结构，全部以 Rust 实现。现有目录不必先运行 `init`。命令名同时接受连字符和下划线。退出码 0 表示命令完成且没有触发本项阻断条件，1 表示检查未通过，2 表示参数、文件读取或执行出错。生成审稿提纲成功、审稿记录结构合规和稿件通过审阅分别是不同的结论。

## 在仓库中试用

```sh
quilltrace style-metrics examples/mini_paper.tex --json
quilltrace section-economy-check examples/mini_paper.tex --max-sections 6
quilltrace structured-review demo --manuscript examples/mini_paper.tex --write
quilltrace structured-review demo --manuscript examples/mini_paper.tex --dispatch
```

第一个命令按文档和章节汇总词数、句长、段落、引用、高频词和连接词。可一次传多个文件或目录，支持 TXT、Markdown 和 TeX。词数采用原版以拉丁字母和数字为主的规则，不适合估算中文稿件字数。章节检查只统计正文中带编号的一级章节。短章节及超过 6 节默认仅给出建议，加入 `--enforce` 才会因超出上限返回 1。

## 独立审稿

上述例子生成 `demo/structured_review.md`、`demo/review_plan.json` 和 `demo/review_prompts/`。这些操作会更新同名文件，已有正式审阅结果时请先保留副本。计划记录稿件 SHA-256 和所选角色，提示文件按方法、贡献、表达三类分别组织，并根据计划提供文献和基线等额外审阅任务。实际审稿由宿主或审阅者独立完成，`--dispatch` 本身只准备文件。

`paper_spine_config.json` 中的 `review_policy` 默认为 `balanced`。生成的提纲带有 `PENDING_EDITORIAL_REVIEW` 标记。在审稿人完成阅读和判断后，正文需要明确状态和至少 200 个字符的 `## Editor synthesis` 或 `## 编辑综合判断`。声明通过却保留大修建议或未解决阻断的记录会被拒绝。严格模式 `strict` 要求三位审阅者的独立部分、编辑综合意见及证据状态。可在 `reviewer_persona` 中设置统一的审阅风格，或通过 `methods`、`contribution`、`clarity` 分别指定。

```sh
quilltrace structured-review demo --validate demo/structured_review.md
quilltrace structured-review demo --validate demo/reviews
quilltrace structured-review demo --validate demo/evidence_review.json --manuscript examples/mini_paper.tex
```

- 第一个命令对未完成的提纲应返回 1。Markdown 校验从审阅文件所在目录读取配置。
- 第二个命令需要 `methods_reviewer.md`、`contribution_reviewer.md` 和 `clarity_reviewer.md` 三份真实结果。两两比较采用序列匹配与词集重合度，相似度超过 0.3 或提及其他角色名称时需人工核查。空白文件或原样提示词也会被拦截。词法检查可能误报。
- 第三个命令复用 `evidence-grounded-review validate`。请同时核对 `ok` 和 `synthesis`。真实记录的受阻审阅也能满足 JSON 证据约定。

## 交付目录

以下命令假定旧版工作目录为 `paper_rewriting_output`。报告默认输出为 Markdown，`--json` 输出结构化数据，`--write` 会另外写入相应 Markdown 文件。

```sh
quilltrace integrity-audit paper_rewriting_output --json --write
quilltrace translate-guard paper_rewriting_output --json --write
quilltrace submission-check paper_rewriting_output/submission_package --json --write
```

| 报告 | 检查范围 |
| --- | --- |
| `integrity_audit.md` | 检查必要文件、严格模式的写作理由表格、依据、TeX 引用和写作过程用语。仅在存在 BibTeX 文件时比对引用键。统计和语言警告需要结合原文判断。 |
| `translation_zh/translate_guard_report.md` | 按写作流程与投稿类型核对译文清单、表格行数、字符密度、全文栏目及中文 Word 交付。默认要求 `final_paper/paper.zh.docx` 和 `word_report.zh.md`，配置 `word_output` 为 `false` 可关闭该项。 |
| `submission_package/submission_check.md` | 根据 `output_language` 和 `translation_package` 核对 `highlights.en.md`、`cover_letter.en.md` 及对应 DOCX。中文使用 `.zh.` 文件名。默认检查 3 至 5 条亮点，每条最多 85 字符，支持 `--min`、`--max` 和 `--max-chars`。 |

投稿包缺少字体或页面几何设置时默认只警告。显式指定 `submission-check --fix-fonts` 会修改投稿包中的 Word 文档，按文本运行单元写入 Times New Roman 和宋体，并将正文页面设为 A4、四边各 1 英寸。每个有改动的原文件先保存为同名 `.bak_fonts` 副本，若备份已存在且仍需修改则停止修改该文件。复杂的模板、分节和主题字体仍需在 Word 中复核。

## 补充材料和投稿库存

```sh
quilltrace supplement-evidence-index paper_rewriting_output/index.json --write-report supplement-report.json
```

索引使用 `schema_version` 为 `1.0` 的 JSON 对象，`package_root` 默认为索引所在目录。仅对可信的本地索引执行检查。文件记录需要 `path` 和 64 位十六进制 `sha256`，实际文件经路径解析后必须位于指定根目录内。

- `main_manuscript` 和 `supplementary_material` 指向两份 UTF-8 文本。
- `claims` 用 `claim_id` 和 `main_text_locator` 标识主张。设置 `requires_supplement` 为真时，至少一项补充材料必须关联该主张。
- `items` 逐项核对标识、类型、用途、主张关联、正文及附件定位文本、出版资源、上传文件和语义审阅凭据。
- `submission_inventory` 允许 `ready`、`needs_author`、`not_applicable` 三种状态。清单为空时会警告，必需项缺少作者确认、豁免理由不足或文件校验失败时会阻断。

[测试中的最小样例](tests/legacy.rs)展示了完整字段。请分别查看 `signals.supplement_evidence_index_valid` 与 `signals.submission_inventory_complete`。此操作不上传文件，`external_submission_ready` 始终为假。

## 兼容边界

保留主要命令参数、核心诊断标识与 JSON 字段。报告措辞、提示模板以及 Markdown、TeX 和自然语言的启发式解析可能与上游不同。对空定位串、无法读取的中文 Word 文档、缺少数据行的严格写作表和库存哈希不一致采取更保守的判断。上述检查无法代替科研结论验证、译文语义对照或投稿授权。

## 中文引文诊断

```sh
quilltrace citation-verification-zh paper_rewriting_output --json --write
```

该命令检查 `citation_support_bank.md` 中的中文作者、书名号内的期刊名、年份与 DOI 线索，将报告写到 `citation_verification_zh.md`。默认离线，显式添加 `--online` 后才使用 curl 向 Crossref 发送非本地条目的 DOI，可用 `--max-checks` 限制查询数。仅标记为 `本地` 或 `local` 等明确本地来源的条目会按来源跳过，联网前请核对来源列。

`ok=true` 仅表示非空表格完成诊断。格式不全的条目标为 `INCOMPLETE`，其余条目沿用 `SUSPICIOUS` 表示仍待查证。作者姓名匹配和 DOI 可解析均无法证明文献真实或支持相关论断。`complete_verification` 始终为假。
