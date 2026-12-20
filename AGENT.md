# 自动研究调度

LumaThesis 在本机按论文任务调度研究作业。配置、启动和答复都是显式操作。每次启动最多处理 1 到 10 个阶段，默认 1 个。遇到选择、需要补充材料、复核未通过或任务版本变化时停止。进入交付阶段只会生成本机文件。

## 使用 Codex

先在相同账户下完成 Codex CLI 的安装和登录。使用支持 `exec --ephemeral --ignore-user-config --output-schema` 的原生程序。以下示例使用 PowerShell，路径请换成实际的 `codex.exe`，不要指向 npm 的 cmd 启动脚本。

```powershell
$qt = ".\lumathesis.exe"
$profileRoot = "$env:LOCALAPPDATA\LumaThesis\Profile"
& $qt agent --profile-root $profileRoot configure --program "C:\Tools\codex.exe" --codex --max-stages 3 --timeout-seconds 1800
& $qt web --profile-root $profileRoot --open
```

在工作台内新建任务或选择已有任务，核对设置和材料。Codex 模式下，请先确认你有权将任务内容、稿件和相关材料交给所配置的模型处理，在高级设置勾选允许 Codex 在线处理并保存。公开文献检索使用单独的开关。自动研究面板提供启动、答复、取消和最近 100 条运行记录。遇到选择时请到「待确认」作出选择，再点「继续研究」。

配置文件只接受本机 CLI 写入，启动时会核验登记的程序路径和 SHA-256。升级 Codex 后需重新配置。生成和复核分别启动临时进程，生成阶段使用工作区写入模式，复核阶段使用只读模式。两次调用可使用同一个模型或账户，仍需作者核查科学内容与独立性。模型调用可能产生费用。每次作业最长 7200 秒，默认 2700 秒，同时受任务内更短的时间上限约束。当前驱动无法执行精确的 Token 或费用硬上限，填写这些限制时自动研究会拒绝启动。

## 命令行

下例与工作台使用相同的任务和作业。请将 `demo` 替换为已在工作台保存设置的任务编号。

```sh
lumathesis agent --profile-root ./profile start demo
lumathesis agent --profile-root ./profile status demo
lumathesis agent --profile-root ./profile reply demo --message "只采用已核实的试点样本" --wait
lumathesis agent --profile-root ./profile history demo
lumathesis agent --profile-root ./profile cancel demo
lumathesis agent --profile-root ./profile disable
```

作业状态写入 SQLite。同一任务只允许一个活动作业，重复启动返回已有作业。取消只在排队和生成或复核期间有效，已经进入事务的提交继续完成。关闭网页不会取消独立进程。失去心跳超过三分钟的作业在下次查询或启动时标为 `interrupted`。请先检查任务最新版本和已提交阶段，再手动启动。取消或失败后，工作目录内可能留有未登记的草稿。

## 本地适配器

```sh
lumathesis agent --profile-root ./profile configure --program /opt/research/producer --reviewer /opt/research/reviewer --max-stages 3
```

仅使用可信的可执行文件。自定义程序在当前用户权限下运行，LumaThesis 不为它提供操作系统沙箱。只传递少量启动环境变量。程序须自行遵守只读材料、隐私、网络和预算约束。程序路径由本机配置固定，服务不接受任务中提供的任意命令。复核器的程序摘要必须与生成器不同。两者的工作目录均为本任务的 `workspace_root`。

每个进程通过标准输入接收一份 UTF-8 JSON。输入包含任务、版本、阶段、问题编号、配置、材料清单、既往答复、`role`、`expected_payload` 和 `result_schema`。标准输出只写一份最多 8 MiB 的 JSON，成功返回 0。参见 [Rust 集成测试程序](tests/agent.rs)。

- 生成器遵循 [agent-result](src/service/agent-result.schema.json)。`awaiting_user` 时给出问题，`blocked` 时说明缺失证据，两者的 `stage_payload_json` 均为 null。提交时使用 `submit_stage`，并把本阶段 payload 序列化为该字段的字符串。
- J4 研究和 J6 论证图遵循 [学术阶段合同](src/service/academic-stage-answer.schema.json)。省略由调度器绑定的 `producer` 和 `challenger`。来源摘要基于按键排序的紧凑 JSON 加一个换行符。复核输入额外含 `candidate` 与 `subject`。复核器使用 [复核合同](src/service/host-independent-review.schema.json)，此处阶段还允许 J4 和 J6。阻断时必须列明异议。J5 候选会生成明确的待确认选择。
- J8 以 `host_canonical_files.files` 指向实际的 source、pdf、word 文件。J9 的 `host_review_pages.pdf` 和 `host_review_pages.word` 为本机已渲染的 PNG 路径数组。两个阶段均需独立复核，并核验复核前后文件哈希。J10 使用 `{"requested_scope":"local_delivery"}`。服务不会代理投稿、签字或确认作者事实。
- REST 路径以 `/api/v1/tasks/{id}/agent` 为前缀。GET 读取状态，GET `/history` 查看历史。POST `/start`、`/reply` 和 `/cancel` 分别启动、答复和取消。答复需要 `user_message`。写入需工作台凭据和同源请求，建议携带 `expected_version`。

自动回归使用本机测试程序和合成材料。另见[真实在线研究实测和复现方式](RESEARCH_QUALITY.md)。在线模型生成的内容、账户权限、服务可用性和审稿质量取决于实际环境。
