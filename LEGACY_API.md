# 旧版 1.0 文件任务

已有 `integration_job.json` 且需要继续维护原目录时，可以使用本页的十二个 `paperspine5_` 工具。它们以 Rust 实现，对应旧式文件任务。1.1 的 Product Kernel 投影和数据库迁移使用独立入口。

## 启动和查看

在本机为可信任务指定 `--legacy-root`，把服务配置目录放在它之外。省略此选项时只在 `<profile>/legacy` 下查找。旧任务会在原目录写入配置、状态、备份和产物。请先为重要原稿保留独立备份。

```sh
quilltrace mcp --profile-root ./profile --legacy-root ./old-project
```

CLI 也可以调用同一接口。下例从标准输入读取参数，不会执行任务声明的 Python 脚本。

```sh
quilltrace host --profile-root ./profile --legacy-root ./old-project paperspine5_status <<'JSON'
{"job_path":"integration_job.json","host":"codex"}
JSON
```

`job_path` 可为相对旧版根目录的路径或其内的绝对路径。任务中的 `project_root` 相对任务文件解析，须同时包含任务定义、稿件和输入输出文件。以下是只维护 TeX 源文件的最小示例。

```json
{
  "schema_version": "1.0",
  "job_id": "demo",
  "project_root": ".",
  "paper": {"output_dir": "out"},
  "figure": {"job_dir": "figures", "candidate_count": 2},
  "manuscript": {"require_pdf": false, "require_word": false}
}
```

同一目录只放一个文件任务。状态使用任务旁的 `integration_state.json`。服务通过文件锁串行写入，写请求可以带顶层 `expected_version`，取最近快照中的 `state.task_version`。初始化前为 0。任务定义变化、版本冲突及源文件哈希变化会导致相关写入被拒绝。请使用单独副本验证与旧程序的兼容性，避免同时用两个程序修改同一目录。

## 工具

所有工具都需要 `job_path`。表中省略共同前缀 `paperspine5_`。

| 工具 | 其他参数 | 作用 |
| --- | --- | --- |
| `status` | 可选 `host` | 查看配置、当前阶段、下一步、问题、稿件和交付摘要 |
| `save_configuration` | `configuration` | 在进入图件流程前校验旧版字段，写入 `paper_spine_config.json` 和 Markdown |
| `advance` | 无 | 检查交接材料、图件候选、正文交接和五项就绪结果。修复缺失文件后可重试 |
| `record_signal` | `signal` | 记录信号。宿主 `continue` 可继续推进，涉及用户确认的信号需要 Web 批准 |
| `record_decision` | `decision` | 校验所有图件及面板选择，批准后保存并装配文件 |
| `manuscript_status` | 无 | 读取 TeX 章节、版本、源稿和产品哈希、四组回执状态 |
| `save_manuscript_revision` | `revision` | 核对 `base_source_sha256`，根据 `sections` 和可选 `front_matter` 构建新版本 |
| `restore_manuscript_revision` | `request.revision_id` | 从指定修订写入前的备份恢复，验证原始哈希并创建新的修订记录 |
| `confirm_manuscript_revision` | `confirmation.revision_id` 和 `confirmation.hashes` | 核对产品、就绪检查和回执后，要求用户批准准确版本 |
| `answer_user_input` | `resolution` | 按 `issue_id`、`resume_token` 和允许的 `action` 验证回答或本机材料 |
| `publication_cycle` | `request` | 检查期刊、准备本地包、核对或生成回复文本、准备转投计划 |
| `open_workspace` | 无 | 打开当前任务专用的本机 Web 确认页 |

返回 `status=needs_user_input` 时，用 `open_workspace` 或同一配置目录的 `quilltrace web --profile-root ./profile --open` 打开待确认任务。核对文件与操作后选择同意或拒绝，再让宿主原样重试。确认绑定任务、当前状态、请求内容和关联哈希。仅传入 `source=user` 或 `confirmed=true` 不会代替确认。工作台中的旧版任务用于收集选择，文件内容与详细状态仍通过上述接口读取。

## 稿件与交付

进入 `canonical_paper_ready` 等成稿阶段后，用 `manuscript_status` 取得当前源文件哈希。提交完整章节列表，保留需要的章节及星号选项。示例如下。

```json
{
  "job_path": "integration_job.json",
  "revision": {
    "base_source_sha256": "替换为本次读取的 source_sha256",
    "sections": [
      {"section_id": "section-1", "title": "Introduction", "body": "Revised text.", "starred": false}
    ]
  }
}
```

默认从 `out/final_paper/main.tex` 读取正文，按顶层 `\\section` 或 `\\section*` 分节。旧版本保存在 `out/manuscript_revisions/<修订编号>/before/`。需要 PDF 时支持 `auto` 或 `tectonic`，使用本地 Tectonic 的 `--untrusted --only-cached`。需要 Word 时使用本机 Pandoc 的 `--sandbox`。仅把主源文件交给临时构建目录。缺少可执行程序、离线宏包、外部图件或自定义样式时，重建可能失败。失败记录和候选文件保留，任一所需产品编译失败时保留原稿。显式关闭的产品不会自动更新。

手工复核后更新四组回执及输出目录的 `progress.json`、`progress_check.json` 或 `paper_progress.json`。确认使用 `is_complete` 与 `readiness` 下的 `scientific_content_ready`、`visual_ready`、`citation_verified`、`metadata_ready`、`artifact_portable` 五项布尔值。四组回执按原任务的 `manuscript.receipt_groups` 或默认文件名核对存在性、非空、修改时间和哈希。请勿通过手填通过标记代替实际审核。

`publication_cycle` 的 `request.operation` 支持 `profile_check`、`assemble`、`rebuttal_check`、`rebuttal_render`、`transfer_plan`。`request.inputs` 按操作给出 `profile`、`plan`、`review_round` 或 `origin_profile`、`destination_profile`、`transfer_request` 的项目相对路径。生成文件时可用 `request.outputs.directory` 指定空目录。服务会保存本机请求和结果，绝不投稿、缴费或申请版权。

## 与原版的差异

- 图件使用已生成的文件及元数据，支持保留原图、候选检查、人工选择和本机装配。未运行 FigMirror 自动绘图或排名，正文交接为简化的 JSON 清单。
- 进度来自已存在的报告和状态。默认不会调用旧版 Python 进度或交付程序。任务输入、可访问路径和外部编译器受到额外限制。
- 章节编辑适合普通单文件 LaTeX。复杂宏、嵌套标题、多文件编译及旧构建失败的原引擎重试未完整移植。修复失败原因后请重新提交原修订。
- 期刊和返修流程检查常见字段、文件和证据，尚未覆盖原版全部刊物规则、自动排版和人工判断。输出仅供本地复核，授权和投稿仍由作者独立完成。
