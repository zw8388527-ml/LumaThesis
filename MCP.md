# LumaThesis 本地服务

`lumathesis mcp` 通过 [MCP stdio](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports) 接收逐行 UTF-8 JSON-RPC 消息。标准输出只写协议响应。工具结果同时有 JSON 文本和 `structuredContent`。每条请求最多 8 MiB。服务支持初始化、ping、工具枚举与调用、资源模板及读取，未提供远程 HTTP MCP、资源订阅和多用户认证。

## 升级到 0.12

升级后重新连接宿主并刷新工具列表。新版使用 `lumathesis_` 和 `lumathesis5_` 两组工具前缀，资源地址以 `lumathesis://` 开头。脚本中固定的工具名、资源 URI、消息协议标识和技能路径需要同步更新。使用 `lumathesis host tools --profile-root ./profile` 读取当前工具和输入约束，使用 `lumathesis host methods --local --stage research --include-text` 检查内嵌研究方法。不要批量替换旧数据库中的文本，操作回执与部分证据受哈希约束。

## 连接客户端

在 MCP 客户端配置中替换可执行文件和任务目录的绝对路径。Windows 路径可以用正斜杠，使用 [Windows 插件](WINDOWS.md) 注册时会自动生成本机配置。

```json
{
  "mcpServers": {
    "lumathesis": {
      "command": "C:/Tools/LumaThesis/lumathesis.exe",
      "args": ["mcp", "--profile-root", "C:/Research/LumaThesisProfile"]
    }
  }
}
```

Web、MCP 和下文的 `host` 命令使用同一配置目录。该目录包含 SQLite 数据库、文件副本、任务工作目录和会话控制文件。只允许可信的本机用户和宿主访问。不要放进同步的公开仓库或授权为研究材料。普通进程不能代替用户作选择。独立审核者在单独进程加 `--reviewer-id reviewer2`，才会出现 `lumathesis_submit_review`。参数用于声明本机进程身份，不能证明审核独立性。

## 用命令行演练一个请求

以下命令适用于 Bash 或 zsh。先启动 [网页](WEB.md)，在另一个终端从相同目录执行后续命令。

```sh
lumathesis web --profile-root ./profile --open
```

```sh
lumathesis host tools --profile-root ./profile --tool lumathesis_open_task
lumathesis host call --profile-root ./profile --tool lumathesis_open_task --arguments-file - <<'JSON'
{"request":{"schema_version":"1.1","task_id":"demo","command_id":"open-1","expected_version":0,"payload":{"mode":"open","title":"材料复核示例"}}}
JSON
lumathesis host snapshot --profile-root ./profile --task-id demo --summary
lumathesis host methods --profile-root ./profile --task-id demo --stage research --include-text --max-lines 20
lumathesis host call --profile-root ./profile --tool lumathesis_request_decision --arguments-file - <<'JSON'
{"request":{"schema_version":"1.1","task_id":"demo","command_id":"ask-1","expected_version":1,"payload":{"decision_id":"direction","task_version":1,"requested_by_command_id":"ask-1","decision_type":"motivation","prompt":"优先核对哪项材料？","allowed_decisions":[{"option_id":"data","label":"原始数据"},{"option_id":"protocol","label":"研究方案"}],"scope_refs":["intake"],"expires_at":null}}}
JSON
lumathesis host wait --profile-root ./profile --task-id demo --after-version 2 --wait-seconds 15 --once
lumathesis host snapshot --profile-root ./profile --task-id demo
```

在网页选中 demo 并提交选择。等待工具只观察版本变化，需读取 `decisions` 中对应的 `status` 和 `resolution`。省略 `--once` 时宿主命令在正常超时后继续等待，可用 Ctrl+C 取消。单次 MCP 等待范围为 1 至 50 秒。等待时同一连接可以继续读写。

`host methods` 支持按阶段选择内置方法，用 `--resource lumathesis/references/research.md` 读取指定文件。使用返回的 `next_start_line` 作为下一页 `--start-line`，同时传 `--expect-sha256` 检查内容未变动。可用 `--local` 跳过任务读取。

## 接口约定

| 环节 | 工具名 |
| --- | --- |
| 任务与历史 | `lumathesis_open_task`、`lumathesis_import_legacy_task`、`lumathesis_list_tasks`、`lumathesis_get_task`、`lumathesis_list_task_events`、`lumathesis_wait_for_task_change`、`lumathesis_recover_operation` |
| 资料与研究 | `lumathesis_authorize_materials`、`lumathesis_save_configuration`、`lumathesis_commit_milestone`、`lumathesis_bind_evidence` |
| 绘图与投稿检查 | `lumathesis_generate_figures`、`lumathesis_rank_figures`、`lumathesis_audit_journal`、`lumathesis_layout_journal`、`lumathesis_check_journal_layout` |
| 选择与交付 | `lumathesis_request_decision`、`lumathesis_publish_artifact`、`lumathesis_submit_review`、`lumathesis_resolve_finding`、`lumathesis_check_delivery`、`lumathesis_prepare_delivery` |
| 阶段管理 | `lumathesis_get_runner_snapshot` 和 `lumathesis_runner_` 下的 bootstrap、materials、resume、answer_issue、academic_answer、confirm_contribution、figure_candidates、final_mappings |
| 较早的宿主 | `lumathesis5_health`、`lumathesis5_create_task`、`lumathesis5_import_legacy_task`、`lumathesis5_get_task`、`lumathesis5_list_tasks`、`lumathesis5_readiness`、`lumathesis5_list_artifacts`、工作台启停和部分 Runner 别名 |

具体参数以 `lumathesis host tools --profile-root ./profile` 的输出为准。推荐使用 1.1 版命令结构。写入时传当前 `expected_version` 或阶段命令的 `expected_revision`。成功后返回最新任务。版本冲突时重新读取并判断能否继续。同任务、同命令编号、同内容原样重试只返回当前任务和首次提交版本。响应丢失时可用 `command_id` 作为 `operation_id` 查询提交事件。版本、命令索引、成果字节在同一 SQLite 事务内提交。后台研究作业通过[调度器](AGENT.md)单独启动，普通 MCP 调用不会触发模型，也不会重试远程操作。

MCP 资源模板为 `lumathesis://tasks/{task_id}/{view}`。`view` 支持 summary、materials、evidence、manuscript、review、delivery。资源只返回对应任务的 JSON 视图。

### 文件和交付

1. 将宿主真实生成的成果写入 `workspace_root` 下的 `paper/`。外部输入须通过绝对目录和只读 grant 单独授权。导入时在 `source` 下填写 `relative_path`，读取授权目录再加 `grant_id`。拒绝越界、链接、Windows 保留名和超过 128 MiB 的文件。
2. 例如发布 TeX 的 payload 为 `{"artifact_id":"tex1","artifact_type":"tex","stage":"draft","source":{"relative_path":"paper/draft.tex"}}`。服务计算哈希并保留快照。替换稿件须使用新编号，同一文档的旧版本保留历史。稿件不同附件可指定不同 `document_id`。图件替换显式列出 `supersedes_artifact_ids`。
3. 用 `lumathesis_check_delivery` 预检 ZIP，参数例如 `{"request":{"task_id":"demo","package_path":"paper/delivery.zip","required_formats":["tex"]}}`。预检无写入。检查当前成果与压缩包成员的 SHA-256，嵌套压缩包不作正文。归档最多 4096 项，解压总量最多 512 MiB。
4. 独立审核者阅读当前文件并提交 `reviewed_artifact_ids`、意见和可选结论。解决意见时用当前版本的十进制字符串作为 `revision_id`。有阻断结论时需重新审核。记录审核覆盖与明确判定通过是不同状态。
5. 发布 `delivery_package` 后再用 `lumathesis_prepare_delivery`。未决选择、未解决的审核问题、缺少独立审核、缺少格式或字节不符都会阻止交付。成功仅表明本地交付包就绪。`submission_ready` 和 `external_action_authorized` 始终为 false。

### 旧版接口与限制

兼容工具使用 `lumathesis5_*` 前缀。可用 `lumathesis host --profile-root ./profile tools` 查看实际参数。兼容名称不代表内部事件、私有状态或所有验证规则完全一致。可选的 `user_data_root` 只能与本机配置目录一致，旧版 Runner 的 `actor` 字段不赋予权限。

- [12 个旧文件任务工具](LEGACY_API.md) 使用 `--legacy-root`。导入 1.0 job JSON 为新任务时仅保存快照。已有 SQLite 目录请用[迁移命令](MIGRATION.md)。
- `lumathesis5_command` 接受包含 task_id、command_id、expected_revision、command_type 和 payload 的 envelope，支持 task.rename、task.set_status 和 task.configure。宿主保留写入者身份和权限。Runner 操作请使用各自的类型化工具。
- `lumathesis5_runner_request_revision` 以最新 Web 反馈为准，需完全匹配 scope 和 feedback。保留旧成果，重新打开同一个任务。`lumathesis5_runner_renew_delegated_grant` 只在旧授权到期且材料未变时重开配置。新授权必须重新由用户明确批准。
- `lumathesis5_runner_answer_host_materialized_stage` 接受与当前任务、版本、issue 和 resume_token 绑定的阶段答复。J8 和 J9 由独立 `--reviewer-id` 进程提交复核，J10 只允许本地交付。支持的文件与页面字段见[自动研究](AGENT.md)。建议提交复核前冻结的 subject 防止文件改变。旧版全部图件映射证明、论文质量与实际独立性仍需人工核对。

### 可撤销的本地委托

默认不允许代理替用户作选择。只有在 Web 用户明确同意后，客户端才可向 `/api/v1/tasks/{id}/delegation` 发送带版本和命令编号的 POST 请求。payload 包含 `explicit_user_grant`、1 至 1440 的 `minutes` 和非空 `decision_classes`。只申请本次需要的类别，例如 `["motivation_selection"]`。如需撤销，向同一路径下的 `/revoke` 提交新命令和空 payload。配置或授权材料变更时旧委托失效。

`lumathesis_apply_delegation` 需传入 request，其 payload 含 grant_id、decision_id、option_id 和 reason。服务核对材料快照、有效期、允许的类别及选项，记录来源为 `delegated_local_test`。支持研究动机、贡献、本地目标边界、保留或修改图件及省略图件。作者事实、投稿和外部操作不在委托范围内。独立的图件补充决策仍需要 Web 处理。

服务在调用前校验请求，任务结果与本机工作台使用同一套数据结构。

## 在任务中绘图及审计

先用 `lumathesis_get_task` 读取 `workspace_root` 和最新 `task_version`。将含 `split,baseline,treatment` 表头的数据置于该工作区的 `paper/pairs.csv`。下面给出 `lumathesis_generate_figures` 的参数示例。绘图属于写操作，命令重放和版本冲突遵循任务约定。给新一轮配置分配不同的 `job_id`。

```json
{"request":{"task_id":"demo","expected_version":1,"command_id":"draw-1","payload":{
  "job_id":"trial","config":{"candidate_count":3,"review_mode":"manual","figures":[
    {"figure_id":"F1","figure_kind":"data","source_data":["paper/pairs.csv"],"x":"split","y":["baseline","treatment"],"title":"Split comparison"}
  ]}}}}
```

返回的任务包含 `last_figure_job`。完整报告位于 `paper/figure-candidates/job-trial/ranking.json`。可用 `lumathesis_rank_figures` 传入 `{"task_id":"demo","job_id":"trial"}` 从当前数据和产物重新计算排名，详情见 [FigMirror](FIGURES.md)。该操作只读。选中候选不会自动通过论文审核。

`lumathesis_audit_journal` 接受 `{"task_id":"demo","profile":"paper/journal.json","manuscript":"paper/main.tex","phase":"writing"}`。终稿检查可指定 `"phase":"final"` 并提供 `plan`，页数检查可传 `rendered_pdf`。输入均须位于此工作区的 `paper/` 下。读取返回的 `status` 和问题列表判断是否需要修改，详见[期刊审计](JOURNAL.md)。

### 套用与复核期刊模板

将所需模板、适配器配置、正文和文献库放在同一任务的 `paper/` 下。可使用 [examples/journal](examples/journal) 中的演示材料。将下面的参数传给 `lumathesis_layout_journal`，替换为最新版本号和未使用的任务内作业编号。

```json
{"request":{"task_id":"demo","command_id":"format-1","expected_version":1,"payload":{"job_id":"ieee","layout":"paper/ieee.json","manuscript":"paper/pilot.tex"}}}
```

返回任务内的 `last_journal_layout` 给出新稿和回执的位置。原稿不变。要校验文件变化，可只读调用 `lumathesis_check_journal_layout`。

```json
{"task_id":"demo","layout":"paper/ieee.json","manuscript":"paper/journal-layouts/job-ieee/main.tex","receipt":"paper/journal-layouts/job-ieee/layout_receipt.json"}
```

源文件检查通过后，仍需编译、查阅实际页面和核对投稿要求。两个接口均不会执行模板脚本或向期刊发送文件。
