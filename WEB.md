# 多任务论文工作台

在本机为一组任务选择独立配置目录。在 Web、MCP 和命令行中使用同一个绝对路径。以下示例中的 `./profile` 相对于当前工作目录。

```sh
lumathesis web --profile-root ./profile --open
```

前台服务默认在 `127.0.0.1` 随机端口监听。省略 `--open` 时可手动打开终端打印的完整网址。已有服务时，带 `--open` 的命令会请现有实例重新打开页面。另开终端可查询或停止服务。

```sh
lumathesis web --profile-root ./profile --status
lumathesis web --profile-root ./profile --stop
```

每个配置目录只允许一个工作台实例。状态查询返回的地址不含访问令牌。重启服务后需要使用新的完整网址。旧的 `lumathesis serve ROOT` 仍用于单个 `.lumathesis/task.json` 任务。新工作台和 MCP 共享自己的 SQLite 数据库。

## 用一篇论文走完流程

1. 在左侧新建任务或选择助手已经创建的任务。复制续写信息可以把任务编号和本机工作目录带回原宿主对话。浏览器只负责与本机服务交互。研究、写作、绘图仍由宿主和作者实际完成。
2. 在「任务设置」核对研究范围、目标期刊、语言和输出格式。文献数量、作者语言及预算是给宿主的偏好。可登记本机材料文件夹供本任务只读使用。材料目录应与配置目录分开。
   保存后可选择在[自动研究](AGENT.md)面板按阶段运行已在本机登记的程序。程序可能读取授权材料。使用 Codex 前需专门同意在线处理，研究过程中可取消或答复提问。
3. 在「待确认」阅读选择依据、风险及候选文件，提交明确选择。关联图件在申请后发生变化时，服务会拒绝确认，请让助手重新提交。助手应读取具体选择和反馈再继续。
4. 在「图件与交付」勾选两个候选进行并排查看。服务在当前任务目录的 `paper/figures/`、`paper/figure-candidates/` 中识别常见图片和 PDF，在 `paper/references/` 中识别 PDF。扫描最多列出 512 份文件，目录深度上限为 16。候选随本机文件更新。已登记成果使用发布时保存的字节，下载前核对 SHA-256。
5. 在「审阅与反馈」查看问题，直接提交文字或导入不超过 32 KB 的 UTF-8 Markdown、TXT 意见。提交前可编辑文字。服务保存意见和范围，最多 32000 个字符。原文件不作为附件保存。返修保留旧成果并标记需要重新检查的记录。
6. 在「进度记录」核对里程碑、证据和版本变化。发现内容未更新时，可手动刷新。连接中断后使用「原样重试」会复用同一个操作编号。

浏览器支持常见图片、PDF 及文本预览。PDF 显示依赖本机浏览器。预览限制为 32 MB，文本最多显示前 512 KB。Word、TIFF 等格式请下载到本机查看。工作台中的就绪状态只表示对应的本地检查结果，请在分享或投稿前自行核对内容、权限及匿名化要求。

## 本机 REST 接口

浏览器地址中 `#` 后的随机字符串是该实例的访问凭据，保存在当前标签页会话里。请勿发送给其他人、粘贴到宿主聊天或提交到仓库。禁止将本机服务和配置目录开放给其他用户。服务不提供互联网身份验证、TLS 或多人权限隔离。

接口使用 `/api/v1` 前缀。所有 API 请求带 `Authorization: Bearer <令牌>`。写入还需 `Content-Type: application/json` 和与监听地址相同的 `Origin`，如 `http://127.0.0.1:41234`。JSON 请求上限为 256 KiB。调用者不能指定会话身份。

| 方法 | 路径 | 用途 |
| --- | --- | --- |
| GET | `/session`、`/capabilities` | 当前服务版本、会话信息和功能 |
| GET / POST | `/tasks` | 列表、创建或恢复任务 |
| GET | `/tasks/{id}` | 最新完整任务 |
| GET / POST | `/tasks/{id}/configuration`、`/materials`、`/milestones`、`/decisions`、`/artifacts`、`/reviews`、`/feedback` | 读取与登记。后续各短路径均相对 `/tasks/{id}` |
| POST | `/decisions/{decision_id}/resolution` | 用户确认。路径编号必须和正文一致 |
| POST | `/evidence-links`、`/findings/{finding_id}/resolution` | 证据绑定和解决审核问题 |
| POST | `/check-delivery`、`/delivery`、`/recovery` | 只读核对候选包、准备交付、查询已提交操作 |
| GET | `/findings`、`/readiness`、`/delivery/manifest`、`/host-handoff` | 审核问题、就绪情况、交付记录和续写定位 |
| GET | `/artifacts/{artifact_id}/download`、`/figure-files` | 下载登记成果，列出候选及参考 PDF。使用条目返回的 `content_url` 读取候选 |
| GET | `/skill-files`、`/skill-files/{name}` | 按最新任务即时生成七份 JSON 视图，覆盖任务、配置、材料、动机、图件、反馈和交付。各请求需比对 `task_version`，不会写入磁盘 |
| GET | `/events?after_sequence=0` | 事件列表。使用 `Accept: text/event-stream` 获取以 `snapshot-end` 结束的事件快照，支持 `Last-Event-ID` 游标 |
| GET | `/runner` | 当前阶段与待答事项 |
| POST | `/runner/bootstrap`、`/runner/materials`、`/runner/resume`、`/runner/figure-candidates`、`/runner/final-mappings`、`/runner/revision-request` | 初始化、登记材料、恢复、候选与映射登记、返修 |
| POST | `/runner/issues/{issue_id}/answer`、`/academic-answer`、`/contribution-confirmation` | 当前事项的配置、学术回答或绑定已确认的贡献选择，三个动作均位于同一事项路径下 |

创建任务的 JSON 正文示例如下。

```json
{
  "schema_version": "1.1",
  "command_id": "example-create-1",
  "expected_version": 0,
  "payload": {"mode": "open", "title": "本机演练"}
}
```

一般写入使用上述请求结构。从响应的 `projection` 读取任务，下一次写入使用新的 `command_id` 和当前的 `task_version` 作为 `expected_version`。丢失响应时原样重放请求。版本不符或同一操作编号内容改变时返回 HTTP 409。独立审核需要以匹配的 `--reviewer-id` 启动服务。只读交付检查、恢复和阶段命令采用相应宿主工具的参数，路径补入任务或事项编号。工作台不会执行任意宿主命令，不提供通用文件浏览器。

旧客户端可在任务下使用 commands、agent、agent/start、agent/reply、artifacts/{id}/content 和 figure-references/{id}/content。下载当前本地 ZIP 用 GET local-package?expected_revision=任务版本&expected_build_id=构建号。构建号从 session 读取。可附加 package_revision 绑定交付版本。过期、重复或缺失参数会被拒绝。

文件桥按需生成只读视图，事件快照与阶段记录使用 LumaThesis 的实现。旧版运行目录、全部私有字段、旧版页面及其自动重连协议仍有差异。
