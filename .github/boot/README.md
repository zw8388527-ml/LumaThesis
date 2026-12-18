# Windows 真实重启验证

[0.10.1 签名程序的实测报告](report-0.10.1.json)对应 [Windows Server 2022 作业](https://github.com/zw8388527-ml/QuillTrace/actions/runs/50251296169/job/154987043732)。同一台 Hyper-V 客户机在登记任务之后重启。任务计划程序记录了开机触发事件 118，LocalService（`S-1-5-19`）运行两轮后正常退出。

| 检查点 | 实测结果 |
| --- | --- |
| 重启前和重启后的系统启动时间（UTC） | 2026-12-18 07:57:19 和 07:59:48 |
| 任务实例 | `642942b2-5b4f-4c45-bb3a-b90405dc74e6` |
| 开机触发、任务结束（UTC） | 08:00:22 和 08:02:00 |
| 第一轮 | 通过 HTTPS 取得固定的 2026 年样例书目，Biber 2.17 参与排版，生成新 PDF 和 DOCX |
| 第二轮 | 间隔 31.34 秒，内容未变，复用两份文档及排版报告 |

## 再次验证

1. 在本仓库的 [Windows boot verification](https://github.com/zw8388527-ml/QuillTrace/actions/workflows/reboot.yml) 页面选择 **Run workflow** 和 `main`。请先查看 [Microsoft Windows Server 2022 评估版说明和许可条件](https://www.microsoft.com/en-us/evalcenter/download-windows-server-2022)。获得授权并接受条款后勾选确认项。工作流仅在手动触发且确认许可后运行。
2. 作业在 GitHub 的临时 Windows Server 2022 运行器上校验并部署英文桌面体验版镜像，创建一台使用内部交换机和 NAT 的第二代 Hyper-V 客户机。需要嵌套虚拟化支持。只在客户机中重启，管理连接使用 PowerShell Direct 和一次性本地凭据。
3. 查看作业摘要或下载保留 14 天的 `verified-windows-boot` 产物。产物仅含 `boot-report.json`，不含虚拟磁盘、许可介质或密码。测试结束后清理客户机和安装介质。

## 验证范围

[工具准备脚本](prepare-tools.ps1)固定了 0.10.1 分发包和其中程序的 SHA-256。验证新版时，先核验签名，再同步更新这里和 [客户机脚本](guest.ps1)中的版本和摘要。日常提交由 [Windows x64 工作流](../workflows/windows.yml)单独检查即时构建和签名程序。

[重启检查器](../../scripts/biber-reboot.ps1)在准备阶段生成包含 2025 年虚构文献的基准文档。检查阶段不调用任务的运行接口。它要求新的系统启动时间，同一任务实例的事件 118、100、200、201、102，以及正确的程序、运行账户和退出状态。手动触发事件 110 不能通过。

检查器用 pdftotext 和 Pandoc 分别回读两版文档，核对年份和标题。第二轮必须返回 `unchanged` 与 `reused`，目录、路径和文件哈希保持不变，修改时间不能晚于第一轮完成时间。这里使用可重复的两轮样例，未覆盖长期运行、系统补丁升级或其它 Windows 版本。有关在独立测试机上操作的说明，见 [STARTUP.md](../../STARTUP.md)。
