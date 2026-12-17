# 让 Biber 在登录或开机后自动检查书目

先按[书目导入与更新](BIBER.md)准备原稿、网址授权清单、导入回执及快照。选择稳定的可执行文件位置。每份本地 TeX 输出可以注册一个登录任务或开机任务。请选择其中一种，同时启动的任务会竞争同一把书目锁。

| 触发方式 | macOS | Linux（systemd） | Windows |
| --- | --- | --- | --- |
| 默认 `login` | 当前账户的 `~/Library/LaunchAgents` | 当前账户的 `systemd/user` 目录及 `default.target.wants` | 任务计划程序，当前用户登录时触发 |
| `--scope boot` | `/Library/LaunchDaemons`，指定项目所有者 | `/etc/systemd/system` 及 `multi-user.target.wants`，指定项目所有者 | 启动触发器，以内置低权限 `LocalService` 身份运行 |

`install` 只登记下一次启动，不会立即访问网络、编译、申请提权或更改目录权限。默认离线，每小时核验一次。`--allow-network` 允许检查已经批准的地址。`--follow-updates` 仅适用于持续信任的来源，会接收相同地址的新内容。开机前无法解锁的加密卷、未挂载的网络盘及受隐私保护的目录均可能无法访问。请选用运行账户可访问的本地项目目录。

## 先预览，再选择是否登记

在已导入 `runtime.tex` 的目录中执行。请把文件名换成实际值。预览只读取输入，并输出解析后的程序、绝对参数、工具环境和原生配置。请先核对账户、目标地址及运行选项。

~~~sh
quilltrace biber-watch startup plan runtime.tex --pins pins.json --output local.tex --allow-network --watch-seconds 3600
quilltrace biber-watch startup install runtime.tex --pins pins.json --output local.tex --allow-network --watch-seconds 3600
quilltrace biber-watch startup status --output local.tex
~~~

未指定 `--cycles` 时持续检查到进程结束。若需要先测试一次，可在 `plan` 和 `install` 上附加 `--cycles 1`，这样每次触发都只执行一轮。当前会话要立即使用，可以单独运行 [biber-watch start](BIBER.md)，由操作系统触发的任务会直接运行同一监听逻辑，不会从服务管理器中脱离。

### 更新书目并生成 PDF 和 Word

请先在运行账户下用 `biber-refresh` 验证同一项目可以成功构建。自动执行 TeX 只适用于经过审核的项目与书目。服务运行时不加载交互式终端配置。使用 `--tool-path` 逐个给出包含 Tectonic、Biber、Pandoc 以及按需使用的 Poppler 的可信绝对目录。请根据安装位置和缓存位置替换下面的示范路径。

~~~sh
quilltrace biber-watch startup plan runtime.tex --pins pins.json --output local.tex --allow-network --follow-updates --rebuild --allow-engine --tool-path /opt/tex/bin --tool-path /usr/local/bin --tectonic-cache /srv/author/tectonic --par-tmp /srv/author/par
~~~

核对后，把 `plan` 换成 `install`。额外附件用可重复的 `--include note.tex` 指定。活动书目快照由程序自动加入。`--tectonic-cache` 和 `--par-tmp` 可选，分别控制 `TECTONIC_CACHE_DIR` 和 `PAR_GLOBAL_TMPDIR`。省略时采用运行账户下工具自身的默认值。请确保 Biber 的解包目录和 TeX 缓存归运行账户独占，工具目录不能由其他非受信用户写入。程序将可信目录与系统基本目录组成搜索路径，工具目录里的程序由管理员或用户维护。

## 无人登录时的开机任务

请由管理员在相应系统上显式登记。下例只预览，确认后把 `plan` 换成 `install`。开机模式支持与前述登录任务相同的更新、重建和工具目录参数。

在 macOS 或采用 systemd 的 Linux 主机上，`--user` 须给出真实的非 root 账户名，该账户应拥有项目目录和已导入的 `local.tex`。请使用管理员保护的程序目录，避免以管理员身份运行项目目录中的可修改程序。

~~~sh
/usr/local/bin/quilltrace biber-watch startup plan /srv/paper/runtime.tex --output /srv/paper/local.tex --pins /srv/paper/pins.json --scope boot --user author --allow-network --follow-updates
~~~

在 Windows 上，开机任务需要管理员权限。使用固定的 `--user LocalService` 选项。请先由管理员确认程序位于受保护的本机驱动器，LocalService 对专用项目目录有必要的读写权限，能读取工具及缓存。这个账户与其他本机服务共享，建议将项目和缓存与个人文件隔离。需要用户私有凭据的来源应选择登录任务。程序不会保存密码或改动访问控制列表。

~~~powershell
& 'C:\Program Files\QuillTrace\quilltrace.exe' biber-watch startup plan C:\Papers\runtime.tex --output C:\Papers\local.tex --pins C:\Papers\pins.json --scope boot --user LocalService --allow-network --follow-updates
~~~

Windows 使用系统 Windows PowerShell 调用任务计划程序 COM 接口。任务直接执行 QuillTrace，参数以独立的程序路径与参数串保存。Windows 路径限定为本地盘符绝对路径，不能包含环境变量替换字符。系统若禁用 PowerShell 或 COM，应先联系设备管理员。登录任务使用当前交互身份，开机任务采用 [LocalService](https://learn.microsoft.com/en-us/windows/win32/services/localservice-account) 匿名出站身份。参阅微软的[启动触发器](https://learn.microsoft.com/en-us/windows/win32/taskschd/boottrigger)和[任务注册接口](https://learn.microsoft.com/en-us/windows/win32/taskschd/taskfolder-registertask)。

## 查看和取消

~~~sh
quilltrace biber-watch startup status --output local.tex --scope boot
quilltrace biber-watch status --output local.tex
quilltrace biber-watch stop --output local.tex --wait-seconds 120
quilltrace biber-watch startup uninstall --output local.tex --scope boot
~~~

登录任务省略 `--scope boot`。`startup status` 检查本地配置文件、启用链接或计划任务。`registered` 表示找到了匹配的登记，`configured` 还会检查 systemd 启用链接或 Windows 触发器状态。系统策略、用户手动禁用和设备权限仍可能阻止执行。`biber-watch status` 以进程锁和状态记录判断本轮运行。`stop` 只停止当前进程，`startup uninstall` 只清除之后的启动登记，不删除论文、快照或已生成的文件。Unix 系统上的管理器可能保留当前会话的配置直至下次启动。

- 启动前检查可执行文件、原稿、授权清单、初始回执、额外附件、账户、路径和启动选项。经验证的活动书目允许正常切换。程序升级、工具路径变化或授权材料改变后，请先停止并卸载原登记，再审核和登记新版本。输入不符时在联网和构建前退出，尚未进入监听阶段的错误请查看系统服务日志。
- 文件或任务重名时不会覆盖。手动修改管理器中的定义可能导致拒绝卸载，请用系统管理工具核对。若项目目录已经移动，可在 `--output` 指定登记时的原始规范绝对路径来定位旧任务。
- macOS 使用 Apple 推荐的[按用户或系统管理进程](https://developer.apple.com/library/archive/documentation/MacOSX/Conceptual/BPSystemStartup/Chapters/CreatingLaunchdJobs.html)方式。Linux 采用 [systemd 单元及启用链接](https://www.freedesktop.org/software/systemd/man/latest/systemd.unit.html)管理，系统任务使用 [User 运行身份](https://www.freedesktop.org/software/systemd/man/latest/systemd.exec.html)。登录任务由用户管理器启动，其生命周期受系统登录和驻留设置影响。QuillTrace 不改动这些设置。
