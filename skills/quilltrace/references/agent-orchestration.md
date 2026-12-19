# 在工作台中协作

工作台任务用 task_id 标识。先读任务和最近一次用户决定，再决定另开工作还是接续现有版本。材料和工作目录分开，交给协作者的内容按需要最少提供。

## 读取当前状态

```sh
quilltrace host tools --profile-root ./profile --tool quilltrace_open_task
quilltrace host snapshot --profile-root ./profile --task-id draft7 --summary
quilltrace host methods --profile-root ./profile --task-id draft7 --stage evidence --include-text
```

示例中的 draft7 应替换为已有任务标识。摘要适合定位。作决策前去掉 --summary 读取完整状态。方法分页返回 next_start_line 时，下一次使用 --start-line 并以 --expect-sha256 传入上一页的摘要。版本变化后重新读取。

## 组织并行工作

以同一输入版本分发问题。可以分别复核文献、数据和图表。仅让一位合并者写入主稿。每份返回包含输入版本、检查范围、证据位置、建议改动和未解决问题。独立审阅者在意见收齐前只看指定的原稿及获准材料。

例如，数据复核把样本量从 40 改成了 38。合并者应先核实排除原因，再将更新通知负责图表和摘要的协作者。用旧分母计算的比例、区间和图注需重新生成。不可把旧图直接标成新版本。

## 在写入前后核对

- 先用 tools 读取对应工具的输入约定。按接口区分 task_version 和 revision。写入绑定到刚读取的版本，每项新操作分配新的 command_id。
- 断线时先读取实际任务和该操作的记录。需要重试同一条命令时保持原请求及标识。发生版本冲突后以最新状态重新判断，避免覆盖作者刚提交的选择。
- 需要作者作决定时，列出选项、理由和影响的具体内容。若任务版本为 8，可用下列命令等一次。版本变化还要核对决定本身及适用范围。

```sh
quilltrace host wait --profile-root ./profile --task-id draft7 --after-version 8 --wait-seconds 15 --once
```

## 结束与恢复

取消或失败后核对最后一个已提交的版本。对残留候选文件标明状态。恢复工作前复查输入文件摘要、授权范围和未决选择。发布只选已检查的文件。不要将本地数据库、访问凭据和完整的模型交互记录混入交付包。
