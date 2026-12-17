# QuillTrace 本地服务

`quilltrace mcp` 通过 [MCP stdio](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports) 接收逐行 UTF-8 JSON-RPC 消息。标准输出只写协议响应。工具结果同时有 JSON 文本和 `structuredContent`。每条请求最多 8 MiB。服务支持初始化、ping、工具枚举与调用、资源模板及读取，未提供远程 HTTP MCP、资源订阅和多用户认证。

## 连接客户端

在 MCP 客户端配置中替换可执行文件和任务目录的绝对路径。Windows 路径可以用正斜杠，使用 [Windows 插件](WINDOWS.md) 注册时会自动生成本机配置。

```json
{
  "mcpServers": {
    "quilltrace": {
      "command": "C:/Tools/QuillTrace/quilltrace.exe",
      "args": ["mcp", "--profile-root", "C:/Research/QuillTraceProfile"]
    }
  }
}
```

Web、MCP 和下文的 `host` 命令使用同一配置目录。该目录包含 SQLite 数据库、文件副本、任务工作目录和会话控制文件。只允许可信的本机用户和宿主访问。不要放进同步的公开仓库或授权为研究材料。普通进程不能代替用户作选择。独立审核者在单独进程加 `--reviewer-id reviewer2`，才会出现 `paperspine_submit_review`。参数用于声明本机进程身份，不能证明审核独立性。

## 用命令行演练一个请求

以下命令适用于 Bash 或 zsh。先启动 [网页](WEB.md)，在另一个终端从相同目录执行后续命令。

```sh
quilltrace web --profile-root ./profile --open
```

```sh
quilltrace host tools --profile-root ./profile --tool paperspine_open_task
quilltrace host call --profile-root ./profile --tool paperspine_open_task --arguments-file - <<'JSON'
{"request":{"schema_version":"1.1","task_id":"demo","command_id":"open-1","expected_version":0,"payload":{"mode":"open","title":"材料复核示例"}}}
JSON
quilltrace host snapshot --profile-root ./profile --task-id demo --summary
quilltrace host methods --profile-root ./profile --task-id demo --stage research --include-text --max-lines 20
quilltrace host call --profile-root ./profile --tool paperspine_request_decision --arguments-file - <<'JSON'
{"request":{"schema_version":"1.1","task_id":"demo","command_id":"ask-1","expected_version":1,"payload":{"decision_id":"direction","task_version":1,"requested_by_command_id":"ask-1","decision_type":"motivation","prompt":"优先核对哪项材料？","allowed_decisions":[{"option_id":"data","label":"原始数据"},{"option_id":"protocol","label":"研究方案"}],"scope_refs":["intake"],"expires_at":null}}}
JSON
quilltrace host wait --profile-root ./profile --task-id demo --after-version 2 --wait-seconds 15 --once
quilltrace host snapshot --profile-root ./profile --task-id demo
```

在网页选中 demo 并提交选择。等待工具只观察版本变化，需读取 `decisions` 中对应的 `status` 和 `resolution`。省略 `--once` 时宿主命令在正常超时后继续等待，可用 Ctrl+C 取消。单次 MCP 等待范围为 1 至 50 秒。等待时同一连接可以继续读写。

`host methods` 支持按阶段选择内置方法，用 `--resource paper-spine/references/research.md` 读取指定文件。使用返回的 `next_start_line` 作为下一页 `--start-line`，同时传 `--expect-sha256` 检查内容未变动。可用 `--local` 跳过任务读取。

## 接口约定

| 环节 | 工具名 |
| --- | --- |
| 任务与历史 | `paperspine_open_task`、`paperspine_import_legacy_task`、`paperspine_list_tasks`、`paperspine_get_task`、`paperspine_list_task_events`、`paperspine_wait_for_task_change`、`paperspine_recover_operation` |
| 资料与研究 | `paperspine_authorize_materials`、`paperspine_save_configuration`、`paperspine_commit_milestone`、`paperspine_bind_evidence` |
| 选择与交付 | `paperspine_request_decision`、`paperspine_publish_artifact`、`paperspine_submit_review`、`paperspine_resolve_finding`、`paperspine_check_delivery`、`paperspine_prepare_delivery` |
| 阶段管理 | `paperspine_get_runner_snapshot` 和 `paperspine_runner_` 下的 bootstrap、materials、resume、answer_issue、academic_answer、confirm_contribution、figure_candidates、final_mappings |
| 较早的宿主 | `paperspine5_health`、`paperspine5_create_task`、`paperspine5_import_legacy_task`、`paperspine5_get_task`、`paperspine5_list_tasks`、`paperspine5_readiness`、`paperspine5_list_artifacts`、工作台启停和部分 Runner 别名 |

具体参数以 `quilltrace host tools --profile-root ./profile` 的输出为准。推荐使用 1.1 版命令结构。写入时传当前 `expected_version` 或阶段命令的 `expected_revision`。成功后返回最新任务。版本冲突时重新读取并判断能否继续。同任务、同命令编号、同内容原样重试只返回当前任务和首次提交版本。响应丢失时可用 `command_id` 作为 `operation_id` 查询提交事件。版本、命令索引、成果字节在同一 SQLite 事务内提交。不存在后台研究作业或远程操作重试。

MCP 资源模板为 `paperspine://tasks/{task_id}/{view}`。`view` 支持 summary、materials、evidence、manuscript、review、delivery。资源只返回对应任务的 JSON 视图。

### 文件和交付

1. 将宿主真实生成的成果写入 `workspace_root` 下的 `paper/`。外部输入须通过绝对目录和只读 grant 单独授权。导入时在 `source` 下填写 `relative_path`，读取授权目录再加 `grant_id`。拒绝越界、链接、Windows 保留名和超过 128 MiB 的文件。
2. 例如发布 TeX 的 payload 为 `{"artifact_id":"tex1","artifact_type":"tex","stage":"draft","source":{"relative_path":"paper/draft.tex"}}`。服务计算哈希并保留快照。替换稿件须使用新编号，同一文档的旧版本保留历史。稿件不同附件可指定不同 `document_id`。图件替换显式列出 `supersedes_artifact_ids`。
3. 用 `paperspine_check_delivery` 预检 ZIP，参数例如 `{"request":{"task_id":"demo","package_path":"paper/delivery.zip","required_formats":["tex"]}}`。预检无写入。检查当前成果与压缩包成员的 SHA-256，嵌套压缩包不作正文。归档最多 4096 项，解压总量最多 512 MiB。
4. 独立审核者阅读当前文件并提交 `reviewed_artifact_ids`、意见和可选结论。解决意见时用当前版本的十进制字符串作为 `revision_id`。有阻断结论时需重新审核。记录审核覆盖与明确判定通过是不同状态。
5. 发布 `delivery_package` 后再用 `paperspine_prepare_delivery`。未决选择、未解决的审核问题、缺少独立审核、缺少格式或字节不符都会阻止交付。成功仅表明本地交付包就绪。`submission_ready` 和 `external_action_authorized` 始终为 false。

### 与原流程的差异

- 采用独立配置目录和 SQLite 表。旧版 1.0 job JSON 可以作为只读快照导入新任务，不继承旧授权和审核结论。旧 SQLite、私有恢复日志和原单目录 `init` 任务不会自动转换。
- 阶段推进校验版本、问题编号、恢复令牌、材料清单、上游 JSON 结构、部分来源和身份绑定，保留研究、贡献、证据图、制图、稿件、审阅和打包记录。研究质量、真实独立性、视觉学习和投稿资格仍需实际审核。
- 本版未覆盖全部旧版 `paperspine5_*` 接口、委托授权续期、原版自动研究调度、宿主 J8–J10 文件物化、所有图件映射证明及发布周期。不要用旧客户端假定私有字段、事件结构或自动推进语义完全相同。
- 协议结构提取自 [PaperSpine V6 Web 插件](https://github.com/WUBING2023/PaperSpine/releases/tag/v6.0.0-beta.2) 的公开合同。保留 [MIT 许可](LICENSE)。
