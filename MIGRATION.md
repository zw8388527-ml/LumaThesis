# 迁移旧版 SQLite 任务

`lumathesis migrate` 将旧版产品库中的任务和可验证的成果复制到独立的 LumaThesis 配置目录。命令在本机运行，无需 Python，也不联网。默认只预演。迁移前请关闭旧版工作台、代理和其他写入程序，保留旧配置目录与任务文件。两套产品库各有事务边界，同时写入时无法建立跨库的共同时间点。

## 直接沿用 0.10.x 和 0.11.x 工作台

如果以前用的是 0.10.x 或 0.11.x 工作台，关闭旧版服务并备份整个配置目录。将下面的 `old-profile` 换成原目录，先核对任务列表，再启动工作台。此类升级无需运行 `migrate`。

```sh
lumathesis host --profile-root old-profile lumathesis_list_tasks --arguments '{}'
lumathesis web --profile-root old-profile --open
```

0.12.0 直接读写原数据库，使用原来的工作区与作业记录。新建的配置目录才使用 `lumathesis.sqlite3`。请勿单独重命名或移动数据库和日志文件。若同一目录出现两个版本的数据库，或日志缺少对应的主库，程序会中止。请分别核对备份，在独立目录恢复完整配置后重试。需要降级时，先停止服务，再恢复升级前的完整备份。

外部脚本应改用新版命令和工具名。重试旧命令时保留原来的调用入口、命令 ID、请求正文和版本号。程序核对已有摘要，读取时转换受支持的协议标识，保留题名、文件位置和论文原文。旧式文件任务也能识别先前的配置文件名。保存新配置时使用 `lumathesis_config.json` 和 `lumathesis_config.md`，若新旧配置同时存在则优先读取新版。

## 预演与导入旧版产品库

下面以旧配置目录 `old-profile` 和新目录 `lumathesis-profile` 为例。两者必须分开，不能相互包含。命令也可在 PowerShell 中使用。

```sh
lumathesis migrate --source-root old-profile --profile-root lumathesis-profile
lumathesis migrate --source-root old-profile --profile-root lumathesis-profile --apply
lumathesis host --profile-root lumathesis-profile lumathesis_list_tasks --arguments '{}'
lumathesis web --profile-root lumathesis-profile --open
```

1. 查看首条命令输出的 `domain_available`、`would_import` 和每个任务的 `domain_version`、`kernel_revision`、`verified_outputs`、`skipped`。预演会读取数据库及成果验证其内容，不创建目标目录。若原来使用 Web 工作台而 `domain_available` 为假，请先定位事件库，避免只迁移内核记录。
2. 确认来源和任务数后，使用相同参数加 `--apply`。迁移按本次选定的全部任务一次提交。输出的 `backup` 是快照目录，`imported` 是本次写入数，`unchanged` 是已导入且没有变动的任务数。退出码 0 表示预演或提交成功，错误返回 2。
3. 在新工作台核对配置、旧选择、审阅意见、里程碑和成果。重新授权需要的材料目录，确认配置，并对交付所需文件重新审阅。保留旧目录，直至确认任务和文件齐全。

可重复使用 `--task-id` 限定范围，也可用 `--domain-database` 指定单独保存的 P1 事件库。

```sh
lumathesis migrate --source-root old-user --domain-database old-data/domain/events.sqlite3 --task-id task-123 --task-id task-456 --profile-root lumathesis-profile
```

**默认遇到缺失、越界、损坏或类型不匹配的成果会中止整个批次。** 如果已知旧备份不完整，可先加入 `--skip-unverified` 预演，再决定是否同时加入 `--apply`。跳过的文件列入 `skipped`，不提供下载，也不能用于交付。此选项不放宽数据库、事件序号、投影和任务版本检查。补齐源文件后需迁到独立目录，再比较两个版本。

## 支持的数据布局

程序识别旧版产品注册库与 P1 事件库，按记录结构和版本判断能否导入。

| 数据 | 识别与处理 |
| --- | --- |
| 产品内核 | 需要 `registry/product-kernel.sqlite3`，读写版本兼容 1.2。自动查找源目录本身及其 `user`、`data/tasks`、`tasks`、`data` 子目录。 |
| 事件库 | 识别 `registry/application.sqlite3`、`domain-events.sqlite3` 或 `domain/events.sqlite3`，支持事件格式 1.0、1.1。多个匹配库需明确选择。没有事件库时仅使用内核事件、状态及可校验的成果。 |
| 历史记录 | 核对连续事件序号、任务版本、命令归属、投影和成果记录。若投影缺失，则按已支持的事件类型重建历史，重建的成果保守地标为历史版本。保留旧内核的独立修订号和事件摘要。LumaThesis 在原事件流末尾追加一次 `task.migrated`，后续写入使用新版本号。 |
| 实际文件 | 在原用户数据根目录的 `tasks/<task_id>/runs/<active_run_id>/` 下定位文件。注册路径可来自另一台 Windows 电脑，实际读取限定在本地对应运行目录。拒绝越界、链接与大于 128 MiB 的单个文件。校验公开成果的收据、大小、SHA-256 和媒体类型，再将原始文件字节存入 LumaThesis。 |
| Runner | 支持旧稿 PDF、Word、稿源和交付压缩包，分别验证描述文件及实际文件的哈希。可读取贡献边界选择和运行配置。旧阶段令牌、租约、待执行命令与交付审批不会恢复执行。 |

配置仅保留受支持字段。网络访问、外部处理、上传和交付权限均不继承。旧决定只供回看，旧审阅记录标为过期，开放的问题仍保留。旧版材料授权、身份、命令原文和私密会话数据不会直接并入工作台。程序会过滤已知敏感字段，**自由文本和成果原件仍可能包含敏感内容**，请仅导入可信目录并妥善保管新旧配置。

## 一致性与备份

- 工具将数据库及同名 `-wal` 文件复制到临时目录，在副本上进行 SQLite 只读检查。复制前后和提交前会核对源文件哈希。发现源库变动或非空回滚日志时请先正常关闭旧程序，必要时用旧程序恢复数据库。
- 正式导入使用 SQLite 备份接口，在 `lumathesis-profile/migration-backups/snapshot-…/` 创建数据库快照。目录中有 `product-kernel.sqlite3`、可选的 `domain-events.sqlite3`、目标原有库的 `lumathesis-before.sqlite3` 及记录 SHA-256 的 `manifest.json`。即使只选一项任务，快照也包含整个数据库，可能含敏感信息。快照未复制源目录中的所有散装文件。
- 对同一输入重复执行会校验已导入记录、目标版本和文件字节。完全相同的任务将跳过。若目标已有同名任务、迁入后被编辑、原任务发生变化，或目标数据与已记录摘要不符，则中止并报告冲突，保留现有任务。导入期间的数据库写入出错会回滚，可能留下空的工作目录。
- 需要回看导入前的目标库时，先停用该目录的服务，核对清单哈希。将 `lumathesis-before.sqlite3` 复制到新的空目录并命名为 `lumathesis.sqlite3`，先离线核对数据库内容。任务内的工作区路径仍指向原配置，切勿把旧快照与运行中的数据库或其他版本的 WAL 混用。

## 验证

```sh
cargo test --locked --test migration --test legacy_api
```

[迁移回归测试](tests/migration.rs)和[旧版接口测试](tests/legacy_api.rs)覆盖两代工作台的命令重试、作业摘要校验、数据库冲突和导入前备份。测试使用[内核表结构](tests/migration_kernel.sql)与[事件表结构](tests/migration_domain.sql)构造数据，覆盖带 WAL 的快照、跨平台路径、真实字节导入、预演、重复执行、版本冲突、历史重建、损坏文件、目录越界、未完成操作与批次事务回滚。测试数据为合成样本，未读取真实用户的论文或数据库。
