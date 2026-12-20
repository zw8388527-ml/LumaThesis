# 让 Biber 在登录或开机后自动检查书目

先按[书目导入与更新](BIBER.md)准备原稿、网址授权清单、导入回执及快照。选择稳定的可执行文件位置。每份本地 TeX 输出可以注册一个登录任务或开机任务。请选择其中一种，同时启动的任务会竞争同一把书目锁。

| 触发方式 | macOS | Linux（systemd） | Windows |
| --- | --- | --- | --- |
| 默认 `login` | 当前账户的 `~/Library/LaunchAgents` | 当前账户的 `systemd/user` 目录及 `default.target.wants` | 任务计划程序，当前用户登录时触发 |
| `--scope boot` | `/Library/LaunchDaemons`，指定项目所有者 | `/etc/systemd/system` 及 `multi-user.target.wants`，指定项目所有者 | 启动触发器，以内置低权限 `LocalService` 身份运行 |

`install` 只登记下一次启动，不会立即访问网络、编译、申请提权或更改目录权限。默认离线，每小时核验一次。`--allow-network` 允许检查已经批准的地址。`--follow-updates` 仅适用于持续信任的来源，会接收相同地址的新内容。开机前无法解锁的加密卷、未挂载的网络盘及受隐私保护的目录均可能无法访问。请选用运行账户可访问的本地项目目录。

## 从 0.11 迁移自启任务

安装新版前先用旧程序执行 `biber-watch stop` 和 `biber-watch startup uninstall`。两条命令都需指定原来的 `--output`，注销开机任务时还需加 `--scope boot`。保留旧程序直到完成注销。新版读取旧书目回执时不会自动登记或启动任务。

`lumathesis biber-watch startup status --output local.tex` 中的 `registered` 仅指新版登记。若 `legacy_registered` 为 `true`，同一输出路径和作用域下仍有旧登记或相关文件。请用旧程序核对并注销。新版会拒绝重复安装，也不会删除旧登记。登录和开机任务应分别核查。完成迁移后，按下节重新确认程序、运行账户、目录、联网和编译权限。

## 先预览，再选择是否登记

在已导入 `runtime.tex` 的目录中执行。请把文件名换成实际值。预览只读取输入，并输出解析后的程序、绝对参数、工具环境和原生配置。请先核对账户、目标地址及运行选项。

~~~sh
lumathesis biber-watch startup plan runtime.tex --pins pins.json --output local.tex --allow-network --watch-seconds 3600
lumathesis biber-watch startup install runtime.tex --pins pins.json --output local.tex --allow-network --watch-seconds 3600
lumathesis biber-watch startup status --output local.tex
~~~

未指定 `--cycles` 时持续检查到进程结束。若需要先测试一次，可在 `plan` 和 `install` 上附加 `--cycles 1`，这样每次触发都只执行一轮。当前会话要立即使用，可以单独运行 [biber-watch start](BIBER.md)，由操作系统触发的任务会直接运行同一监听逻辑，不会从服务管理器中脱离。

### 更新书目并生成 PDF 和 Word

请先在运行账户下用 `biber-refresh` 验证同一项目可以成功构建。自动执行 TeX 只适用于经过审核的项目与书目。服务运行时不加载交互式终端配置。使用 `--tool-path` 逐个给出包含 Tectonic、Biber、Pandoc 以及按需使用的 Poppler 的可信绝对目录。请根据安装位置和缓存位置替换下面的示范路径。

~~~sh
lumathesis biber-watch startup plan runtime.tex --pins pins.json --output local.tex --allow-network --follow-updates --rebuild --allow-engine --tool-path /opt/tex/bin --tool-path /usr/local/bin --tectonic-cache /srv/author/tectonic --par-tmp /srv/author/par
~~~

核对后，把 `plan` 换成 `install`。额外附件用可重复的 `--include note.tex` 指定。活动书目快照由程序自动加入。`--tectonic-cache` 和 `--par-tmp` 可选，分别控制 `TECTONIC_CACHE_DIR` 和 `PAR_GLOBAL_TMPDIR`。省略时采用运行账户下工具自身的默认值。请确保 Biber 的解包目录和 TeX 缓存归运行账户独占，工具目录不能由其他非受信用户写入。程序将可信目录与系统基本目录组成搜索路径，工具目录里的程序由管理员或用户维护。

## 无人登录时的开机任务

请由管理员在相应系统上显式登记。下例只预览，确认后把 `plan` 换成 `install`。开机模式支持与前述登录任务相同的更新、重建和工具目录参数。

在 macOS 或采用 systemd 的 Linux 主机上，`--user` 须给出真实的非 root 账户名，该账户应拥有项目目录和已导入的 `local.tex`。请使用管理员保护的程序目录，避免以管理员身份运行项目目录中的可修改程序。

~~~sh
/usr/local/bin/lumathesis biber-watch startup plan /srv/paper/runtime.tex --output /srv/paper/local.tex --pins /srv/paper/pins.json --scope boot --user author --allow-network --follow-updates
~~~

在 Windows 上，开机任务需要管理员权限。使用固定的 `--user LocalService` 选项。请先由管理员确认程序位于受保护的本机驱动器，LocalService 对专用项目目录有必要的读写权限，能读取工具及缓存。这个账户与其他本机服务共享，建议将项目和缓存与个人文件隔离。需要用户私有凭据的来源应选择登录任务。程序不会保存密码或改动访问控制列表。

~~~powershell
& 'C:\Program Files\LumaThesis\lumathesis.exe' biber-watch startup plan C:\Papers\runtime.tex --output C:\Papers\local.tex --pins C:\Papers\pins.json --scope boot --user LocalService --allow-network --follow-updates
~~~

Windows 使用系统 Windows PowerShell 调用任务计划程序 COM 接口。任务直接执行 LumaThesis，参数以独立的程序路径与参数串保存。Windows 路径限定为本地盘符绝对路径，不能包含环境变量替换字符。系统若禁用 PowerShell 或 COM，应先联系设备管理员。登录任务使用当前交互身份，开机任务采用 [LocalService](https://learn.microsoft.com/en-us/windows/win32/services/localservice-account) 匿名出站身份。参阅微软的[启动触发器](https://learn.microsoft.com/en-us/windows/win32/taskschd/boottrigger)和[任务注册接口](https://learn.microsoft.com/en-us/windows/win32/taskschd/taskfolder-registertask)。

## 查看和取消

~~~sh
lumathesis biber-watch startup status --output local.tex --scope boot
lumathesis biber-watch status --output local.tex
lumathesis biber-watch stop --output local.tex --wait-seconds 120
lumathesis biber-watch startup uninstall --output local.tex --scope boot
~~~

登录任务省略 `--scope boot`。`startup status` 检查本地配置文件、启用链接或计划任务。`registered` 表示找到了匹配的登记，`configured` 还会检查 systemd 启用链接或 Windows 触发器状态。系统策略、用户手动禁用和设备权限仍可能阻止执行。`biber-watch status` 以进程锁和状态记录判断本轮运行。`stop` 只停止当前进程，`startup uninstall` 只清除之后的启动登记，不删除论文、快照或已生成的文件。Unix 系统上的管理器可能保留当前会话的配置直至下次启动。

- 启动前检查可执行文件、原稿、授权清单、初始回执、额外附件、账户、路径和启动选项。经验证的活动书目允许正常切换。程序升级、工具路径变化或授权材料改变后，请先停止并卸载原登记，再审核和登记新版本。输入不符时在联网和构建前退出，尚未进入监听阶段的错误请查看系统服务日志。
- 文件或任务重名时不会覆盖。手动修改管理器中的定义可能导致拒绝卸载，请用系统管理工具核对。若项目目录已经移动，可在 `--output` 指定登记时的原始规范绝对路径来定位旧任务。
- macOS 使用 Apple 推荐的[按用户或系统管理进程](https://developer.apple.com/library/archive/documentation/MacOSX/Conceptual/BPSystemStartup/Chapters/CreatingLaunchdJobs.html)方式。Linux 采用 [systemd 单元及启用链接](https://www.freedesktop.org/software/systemd/man/latest/systemd.unit.html)管理，系统任务使用 [User 运行身份](https://www.freedesktop.org/software/systemd/man/latest/systemd.exec.html)。登录任务由用户管理器启动，其生命周期受系统登录和驻留设置影响。LumaThesis 不改动这些设置。

## 怎样确认服务在这次开机后自行启动

`startup status` 检查登记。`biber-watch status` 返回实际运行记录。由系统管理入口启动的任务会记录 `startup.label`、`startup.scope` 与核实过的 `startup.account`。直接用 `biber-watch start` 启动的工作进程在这里返回 null。手动执行系统任务也会产生记录，因此还应比对系统启动时间、任务调度日志、生成文件和书目变更。

### Linux 实测与复核

在 Ubuntu 22.04.5 LTS ARM64 虚拟机中，测试前用一个不能交互登录的普通账户生成标为 2025 年的虚构基线书目及两份文档。之后由管理员登记两轮联网检查，使用固定 GitHub 提交中的 2026 年虚构样例。重启前未手动启动服务。重启后，systemd 按原账户加载服务，第一轮更新书目并生成 PDF、DOCX，第二轮复用相同的文档。分别用 pdftotext 与 Pandoc 回读两份文档的年份并核对摘要。

[0.10.0 实测记录](benchmarks/biber-boot-0.10.0.json)保留系统启动标识的 SHA-256、进程状态、两轮检查、文件摘要与回读条件。发布构建复测时，稿件还包含 160 步递归、动态子文件和本地类与宏包。第二次重启后，两轮都复用了更新后的书目和文档。

联网的系统级任务在 [network-online.target](https://systemd.io/NETWORK_ONLINE/) 之后调度，可能增加等待时间。此目标无法保证远端可达。离线或用户登录任务不增加这个依赖。Linux 上能读到内核启动标识时，状态中还会记录 `startup.boot_id`。以下命令仅查看已有配置和运行记录。先保存重启前的标识，然后在测试环境重启后再次读取，确认标识已改变且与本次服务记录相同。请将示意名称换成登记结果中的 `label`。

~~~sh
cat /proc/sys/kernel/random/boot_id
systemctl show '任务名称.service' -p User -p ExecMainStartTimestamp -p Result -p ExecMainStatus
journalctl -b -u '任务名称.service'
lumathesis biber-watch status --output /srv/paper/local.tex
~~~

### Windows 可重复的重启验证

请在允许重启的专用测试机上，使用管理员 PowerShell 7.2 或更高版本，进入此版本源码根目录。测试创建独立的 Program Files 子目录，仅给 LocalService 程序读取执行权限和样稿目录修改权限。不会更改现有项目或自动重启电脑。联网的开机触发器延迟 30 秒，给网络连接留出准备时间。

1. 用 `Exercise` 注册临时开机任务，调用[任务计划程序运行接口](https://learn.microsoft.com/en-us/windows/win32/taskschd/registeredtask-run)启动一次，核实身份、状态和退出码，随后移除任务和临时样稿。需要同时验证文档重建与复用时，按下一步提供相同的工具路径、缓存和授权参数，将模式改为 `Exercise`。该模式无需重启。省略 `-AllowNetwork` 时只核对一轮离线基线。允许联网时，首轮应返回 `updated`，同一进程等待 30 秒后再自动检查一次，返回 `unchanged`。脚本核对前后版本、两次完成时间和本地书目摘要。

~~~powershell
$exe = 'C:\Program Files\LumaThesis\lumathesis.exe'
.\scripts\biber-reboot.ps1 -Mode Exercise -Exe $exe -AllowNetwork
~~~

2. 真正重启前，先在专用测试机上检查任务计划程序历史记录。若日志原本关闭，请记下此状态，测试后将其恢复。`Prepare` 和 `Check` 需要已启用的日志。脚本本身不更改日志设置。

~~~powershell
$log = 'Microsoft-Windows-TaskScheduler/Operational'
(Get-WinEvent -ListLog $log).IsEnabled
# 仅在原本关闭且允许启用时执行
wevtutil.exe sl $log /e:true
~~~

用 `Prepare` 登记任务。请为下方参数填入受信任、LocalService 可以读取执行的 Tectonic、Biber、Pandoc 和 pdftotext 所在目录。缓存应与 Tectonic 版本匹配，并已具备 article、biblatex 等资源。脚本会将缓存复制到测试目录。只对已审阅的项目开启网络、编译和自动接受书目更新。

~~~powershell
$tools = @('C:\Tools\TeX', 'C:\Tools\Pandoc', 'C:\Tools\Poppler\bin')
.\scripts\biber-reboot.ps1 -Mode Prepare -Exe $exe -ToolPath $tools -TectonicCache 'C:\Tools\TeXCache' -AllowNetwork -AllowEngine
~~~

如果要做 30 分钟连续运行测试，在上述 `Prepare` 命令末尾追加 `-Soak30Minutes`。这会登记 13 轮检查，每轮结束后等待 150 秒。默认仍为两轮短测。全新部署的 Windows 客户机应先完成首次桌面初始化。在两台尚未完成首次桌面登录的评估机上，我们观察到开机任务停在排队状态（事件 325），没有生成监听记录。

3. 保存输出的 32 位测试 ID。正常重启测试机，不手动运行计划任务。重启后用管理员 PowerShell 在相同源码目录执行下列命令。检查阶段不会启动任务。脚本要求开机时间晚于登记时间，且[任务计划程序事件](https://dahall.github.io/TaskScheduler/html/T_Microsoft_Win32_TaskScheduler_StandardTaskEventId.htm)中的开机触发（118）、任务启动（100）、程序开始与结束（200、201）和任务结束（102）具有相同的实例 ID。手动启动（110）、登录触发、实例混用和重复启动都无法通过开机检查。

~~~powershell
$id = '替换为测试 ID'
.\scripts\biber-reboot.ps1 -Mode Check -TestId $id
~~~

连续运行测试请在首轮等待结束前启动 `Check`，让它一直运行到任务完成。检查器每 10 秒采样一次，核对每个等待期内的进程所有者、PID 和运行标识。漏掉等待期会导致验证失败。它自动读取准备阶段的测试模式，长测默认超时为 55 分钟。要验证无人登录的开机行为，可通过 Hyper-V 的 PowerShell Direct 在客户机外发起检查。

4. 检查器会核对 LocalService 身份、任务时间与退出码、各轮更新及复用记录、文件摘要、PDF 和 Word 中的 2026 年文献。需要保留报告时，先复制生成目录。运行下列命令清除该 ID 的测试任务和测试目录，含缓存、报告与样稿。若任务仍在写入，请等待结束再清理。

~~~powershell
.\scripts\biber-reboot.ps1 -Mode Cleanup -TestId $id
# 仅在测试前日志为关闭状态时恢复
wevtutil.exe sl Microsoft-Windows-TaskScheduler/Operational /e:false
~~~

测试使用同一条虚构文献，先将本地年份设为 2025，再读取固定 GitHub 地址的 2026 样例。真实论文的编辑质量和引用准确性需要作者复核。

### Windows 自动化测试的范围

[Windows x64 工作流](.github/workflows/windows.yml)在临时 Windows 主机上依次验证本次编译的程序和已签名的频道发布程序。两次验证分别创建项目和任务，要求实际运行账户为 LocalService（SID `S-1-5-19`），任务退出码为 0，最终书目版本一致。

[工具准备脚本](scripts/windows-biber-tools.ps1)会下载 Windows x64 便携包并在解压前校验 SHA-256。测试使用 Tectonic 0.17.0 的 v33 资源包（biblatex 3.17）、Biber 2.17、Pandoc 3.9 和 Poppler 26.09.0。运行器先用本地样稿联网预热 TeX 缓存。LumaThesis 只使用缓存排版，运行器和 LocalService 使用各自的 Biber 解包目录。工具仅供本次测试使用。

1. 登记任务前，运行器离线生成 2025 年文献对应的 PDF 和 Word，回读两份文档。
2. 任务计划程序启动 `biber-watch`。首轮通过 HTTPS 取得 2026 年书目，要求状态为 `updated` 和 `generated`。检查 Biber 实际读取的书目摘要，用 pdftotext 和 Pandoc 验证新版文档均包含样例题名和新年份，旧版文件保持原样。
3. 约 30 秒后，第二轮须返回 `unchanged` 和 `reused`。检查两轮使用的目录、文件路径、PDF、DOCX 和排版报告的 SHA-256 完全一致，文件修改时间不晚于首轮完成时间。不同程序独立排版的时间戳可能不同，因此只在同一任务内比较文档摘要。

在 Actions 运行摘要中可查看两份程序的任务实例、前后文件摘要和轮询间隔。详细日志在 `Exercise the Windows plugin, Web and MCP` 步骤。常规测试会临时启用历史记录，验证手动启动事件 110 和任务实例，并在结束后清理任务、工作目录及恢复原有日志开关。脚本 `tests/biber_boot_events.ps1` 单独检查错误触发类型、旧记录和混合实例等异常情况。

GitHub 为每个[标准 Windows 作业](https://docs.github.com/en/actions/concepts/runners/github-hosted-runners)分配新的虚拟机。重新运行作业不能证明原系统发生过重启。只有同一台 Windows 在 `Prepare` 后重启并通过 `Check` 才能确认开机触发。

[Hyper-V 重启验证说明](.github/boot/README.md)列出 Windows 10、Windows 11 和 Windows Server 2022 的独立工作流、评估版许可确认方式与报告字段。客户端以第一轮和第十三轮完成时间之差计算连续运行时长，不计入系统安装、重启、任务排队和首次排版的耗时。
