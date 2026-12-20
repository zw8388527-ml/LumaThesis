# Windows 真实重启验证

## 0.12.0 签名版

更名前在临时分支上运行了以下测试。该分支仅调整测试的触发条件、仓库名称检查及固定样例的下载地址。所测 Windows 程序和压缩包的 SHA-256 与正式发布的版本一致。

[Windows x64 测试](https://github.com/zw8388527-ml/LumaThesis/actions/runs/50625005063/job/156210894877)覆盖原生构建、安装包、工作台、MCP 和任务计划程序。[三台 Hyper-V 客户机的完整记录](report-0.12.0.json)包含开机时间、轮询时间和两版文档的 SHA-256。每台客户机都由开机事件 118 触发，运行账户均为 LocalService（`S-1-5-19`）。

| 客户机 | 进程 PID | 轮询次数 | 首轮至末轮间隔（秒） | 重新生成 PDF 和 Word（次） | 复用两份文档（次） |
| --- | ---: | ---: | ---: | ---: | ---: |
| [Windows 10，19045](https://github.com/zw8388527-ml/LumaThesis/actions/runs/50625005057/job/156210894907) | 4624 | 13 | 1801.17 | 1 | 12 |
| [Windows 11，26300](https://github.com/zw8388527-ml/LumaThesis/actions/runs/50625005057/job/156210895131) | 5540 | 13 | 1801.79 | 1 | 12 |
| [Windows Server 2022](https://github.com/zw8388527-ml/LumaThesis/actions/runs/50625005102/job/156210895348) | 4964 | 2 | 30.08 | 1 | 1 |

客户端完成首次桌面初始化后关闭自动登录。重启后无人登录，连续 30 分钟核对同一进程的轮询。Server 采用两轮短测。首轮更新后，两种文档均回读到 2026 年的样例文献。后续各轮书目没有变化，程序复用同一份 PDF 和 Word。

## 0.11.0 历史签名版

以下旧版报告的作业链接指向更名后的仓库。任务名称中的随机后缀以 task_id_suffix 保存，其他测量值保持不变。完整旧版记录仍见[更名前的提交](https://github.com/zw8388527-ml/LumaThesis/tree/a322d45b43e669ecc3992890170e054ea05d47ba/.github/boot)。

[Windows x64 测试](https://github.com/zw8388527-ml/LumaThesis/actions/runs/50468293777/job/155723292698)覆盖原生构建、安装包、工作台、MCP 和任务计划程序。[三台 Hyper-V 客户机的完整记录](report-0.11.0.json)包含开机时间、轮询时间和两版文档的 SHA-256。每台客户机都由开机事件 118 触发，运行账户均为 LocalService（`S-1-5-19`）。

| 客户机 | 进程 PID | 轮询次数 | 首轮至末轮间隔（秒） | 重新生成 PDF 和 Word（次） | 复用两份文档（次） |
| --- | ---: | ---: | ---: | ---: | ---: |
| [Windows 10，19045](https://github.com/zw8388527-ml/LumaThesis/actions/runs/50468293789/job/155723292686) | 4652 | 13 | 1801.13 | 1 | 12 |
| [Windows 11，26300](https://github.com/zw8388527-ml/LumaThesis/actions/runs/50468293789/job/155723292523) | 4540 | 13 | 1802.15 | 1 | 12 |
| [Windows Server 2022](https://github.com/zw8388527-ml/LumaThesis/actions/runs/50468293776/job/155723292560) | 4288 | 2 | 30.08 | 1 | 1 |

客户端完成首次桌面初始化后关闭自动登录。重启后无人登录，连续 30 分钟核对同一进程的轮询。Server 采用两轮短测。首轮更新后，两种文档均回读到 2026 年的样例文献。后续各轮书目没有变化，程序复用同一份 PDF 和 Word。

## 0.10.1 的 Windows 10 和 Windows 11 记录

2026 年 12 月 19 日，[两台客户端的重启和连续运行测试](https://github.com/zw8388527-ml/LumaThesis/actions/runs/50437728213)与 [Windows x64 回归](https://github.com/zw8388527-ml/LumaThesis/actions/runs/50440040187/job/155633851588)均通过。客户端使用签名版 0.10.1，运行数据见[客户端验证记录](report-clients-0.10.1.json)。

| Hyper-V 客户机 | 重启前后两次开机时间（UTC） | 开机触发 | 30 分钟内的文档操作 |
| --- | --- | --- | --- |
| [Windows 10 Enterprise 22H2，19045](https://github.com/zw8388527-ml/LumaThesis/actions/runs/50437728213/job/155626319718) | 03:39:18 → 03:41:59 | 118，PID 4500 | 生成 1 次，复用 12 次 |
| [Windows 11 Enterprise 26H2，26300](https://github.com/zw8388527-ml/LumaThesis/actions/runs/50437728213/job/155626319466) | 03:38:34 → 03:42:08 | 118，PID 5500 | 生成 1 次，复用 12 次 |

[早期复测](https://github.com/zw8388527-ml/LumaThesis/actions/runs/50436251261)在全新镜像尚未完成首次桌面初始化时登记任务。两台机器都记录了排队事件 325，未产生监听状态。完成首次桌面初始化、关闭自动登录并重新登记后，同一份程序通过了无人登录的重启测试。尚未验证从未登录过桌面的新镜像可以直接运行该任务。

### 再次验证 Windows 客户端

[客户端工作流](https://github.com/zw8388527-ml/LumaThesis/actions/workflows/clients.yml)在两台独立的 GitHub 托管运行器中分别创建第二代 Hyper-V 虚拟机。两台客户机均启用安全启动，Windows 11 还启用虚拟 TPM。

1. 先确认有权使用并接受两种 Windows Enterprise 评估版的许可条款，再选择 **Run workflow**、`main` 并勾选许可确认项。工作流使用英文 x64 镜像，先检查长度，再核对 [clients.psd1](clients.psd1) 中的 SHA-256。更新镜像时应复核微软公布的 [Windows 10 22H2](https://download.microsoft.com/download/c/1/1/c11d2ca5-967c-45c0-bc7d-2d9ca3f1fe07/Windows10Enterprise22H2HashValues.pdf) 和 [Windows 11 26H2](https://support.microsoft.com/en-us/servicing/os/windows/docs/2026/09/verify-the-authenticity-of-a-windows-11-enterprise-evaluation-iso-file) 校验值。
2. 在临时客户机中离线完成首次本地桌面初始化。考虑到 [Windows 自动登录次数的行为](https://learn.microsoft.com/en-us/windows-hardware/customize/desktop/unattend/microsoft-windows-shell-setup-autologon-logoncount)，安装脚本重置登录次数，控制器再次禁用自动登录并清除临时登录密码配置。之后才配置网络、生成基准文档、登记任务和重启客户机。
3. 控制器通过 PowerShell Direct 重连原虚拟机，无需登录桌面。检查器在开始和结束时检查控制台用户、Explorer 进程及本次启动以来的桌面启动事件。任务在重启后六分钟仍没有监听状态会触发失败。任务排队事件 325 本身不能证明程序已运行。
4. 测试要求 13 轮都成功。每次等待 150 秒，第一轮和第十三轮完成时间至少相隔 1800 秒。检查器在 12 个等待期内逐次确认同一运行标识、进程 ID、进程所有者 SID 与任务运行状态。任何一次失败、漏轮、替换进程、异常间隔或额外重启都会使测试失败。
5. 两份作业摘要和 `boot-report-Windows10`、`boot-report-Windows11` 产物提供每轮相对完成时间、开始和结束事件、文档摘要与复用次数。产物仅含 JSON，保留 14 天。控制器退出时清理临时虚拟机、内部交换机、NAT、虚拟磁盘和安装介质。

## 0.10.1 的 Windows Server 2022 记录

[0.10.1 签名程序的实测报告](report-0.10.1.json)对应 [Windows Server 2022 作业](https://github.com/zw8388527-ml/LumaThesis/actions/runs/50251296169/job/154987043732)。同一台 Hyper-V 客户机在登记任务之后重启。任务计划程序记录了开机触发事件 118，LocalService（`S-1-5-19`）运行两轮后正常退出。

| 检查点 | 实测结果 |
| --- | --- |
| 重启前和重启后的系统启动时间（UTC） | 2026-12-18 07:57:19 和 07:59:48 |
| 任务实例 | `642942b2-5b4f-4c45-bb3a-b90405dc74e6` |
| 开机触发、任务结束（UTC） | 08:00:22 和 08:02:00 |
| 第一轮 | 通过 HTTPS 取得固定的 2026 年样例书目，Biber 2.17 参与排版，生成新 PDF 和 DOCX |
| 第二轮 | 间隔 31.34 秒，内容未变，复用两份文档及排版报告 |

### 再次验证 Windows Server

1. 在本仓库的 [Windows boot verification](https://github.com/zw8388527-ml/LumaThesis/actions/workflows/reboot.yml) 页面选择 **Run workflow** 和 `main`。请先查看 [Microsoft Windows Server 2022 评估版说明和许可条件](https://www.microsoft.com/en-us/evalcenter/download-windows-server-2022)。获得授权并接受条款后勾选确认项。工作流仅在手动触发且确认许可后运行。
2. 作业在 GitHub 的临时 Windows Server 2022 运行器上校验并部署英文桌面体验版镜像，创建一台使用内部交换机和 NAT 的第二代 Hyper-V 客户机。需要嵌套虚拟化支持。只在客户机中重启，管理连接使用 PowerShell Direct 和一次性本地凭据。
3. 查看作业摘要或下载保留 14 天的 `verified-windows-boot` 产物。产物仅含 `boot-report.json`，不含虚拟磁盘、许可介质或密码。测试结束后清理客户机和安装介质。

## 验证范围

[工具准备脚本](prepare-tools.ps1)固定了 0.12.0 分发包和其中程序的 SHA-256。验证新版时，先核验签名，再同步更新这里和 [客户机脚本](guest.ps1)中的版本和摘要。日常提交由 [Windows x64 工作流](../workflows/windows.yml)单独检查即时构建和签名程序。

[重启检查器](../../scripts/biber-reboot.ps1)在准备阶段生成包含 2025 年虚构文献的基准文档。检查阶段不调用任务的运行接口。它要求新的系统启动时间，同一任务实例的事件 118、100、200、201、102，以及正确的程序、运行账户和退出状态。手动触发事件 110 不能通过。

检查器用 pdftotext 和 Pandoc 分别回读两版文档，核对年份和标题。首轮之后每一轮都必须返回 `unchanged` 与 `reused`，目录、路径和文件哈希保持不变，修改时间不能晚于第一轮完成时间。Server 短测覆盖两轮，客户端连续测试覆盖 30 分钟。多日运行、系统补丁升级、休眠和网络中断恢复不在本次范围内。有关在独立测试机上操作的说明，见 [STARTUP.md](../../STARTUP.md)。
