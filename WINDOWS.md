# LumaThesis Windows x64 插件

请优先下载 [LumaThesis 0.12.0 发布包](https://github.com/zw8388527-ml/LumaThesis/raw/main/distribution/LumaThesis-0.12.0-windows-x64.zip)。CI 的 MSVC 构建用于独立验证，与更新频道的交叉编译包摘要不同。

此包包含原生 Rust 可执行文件、本地 Web 工作台、MCP 服务、六个论文技能和工作台技能。插件使用自己的本地市场 `lumathesis-local`。无需系统 Python，文稿转换等可选功能仍需相应外部工具。

**发布证书为自签名。** Windows 可能显示未知发布者。安装器不会修改系统信任库。请先从可信来源核对 ZIP 摘要，再按[签名说明](https://github.com/zw8388527-ml/LumaThesis/blob/main/SIGNING.md)核对发布证书和时间戳。独立的 Ed25519 更新密钥沿用原公钥。

## 第一次使用

1. 从可信来源取得 ZIP，先在 PowerShell 中用 `Get-FileHash .\LumaThesis-0.12.0-windows-x64.zip -Algorithm SHA256` 与发布者提供的校验值核对。将压缩包完整解压到新的目录。包内清单可检查文件是否损坏，无法证明下载来源。
2. 双击 `Verify.cmd` 核对清单。只使用本地网页时，双击 `Launch.cmd`。浏览器将打开工作台。先保留命令行窗口。点击 `Stop.cmd` 可以停止当前用户的工作台。
3. 需要在 Codex 中使用技能和 MCP 时，先关闭工作台，确认 `codex plugin --help` 可用。双击 `Install.cmd` 安装并注册到当前用户的 Codex。正式 Windows 包会启用自动更新。只需离线安装时请改用下文的命令并加上 `--no-auto-update`。打开新对话，使用 `$lumathesis:lumathesis-web` 进入工作台，或用 `$lumathesis:lumathesis` 处理论文。
4. 用 `Doctor.cmd` 核对安装文件、任务目录、版本和注册状态。网页仅监听本机，带访问凭证的链接请勿分享。文件和审核记录均留在本机。

默认安装目录为 `%LOCALAPPDATA%\LumaThesis\Plugin`。新建的 Web 和 MCP 工作台共用 `%LOCALAPPDATA%\LumaThesis\Profile`。

## 从 0.11 及更早版本升级

1. 在旧程序里运行 `plugin doctor`，记下 `profile_root`。关闭工作台、MCP 和研究调度器，停止书目监听。用原程序取消旧版开机任务和插件注册。停写后备份整个任务目录和原始材料，保留旧安装目录以备恢复。
2. 0.12.0 更改了程序名、发布证书及下载地址。请手动下载并在全新目录解压本版，按上面的首次安装步骤核验。跨版本首次安装请用 `Install.cmd`，旧频道不会自动切换。
3. 默认路径下只有一个工作台数据库时，新版会直接沿用它及其工作目录。新旧默认位置都有数据时，请明确选择目录。若之前自定义了配置目录，请按下文手动安装，将 `--profile-root` 指向原目录。安装程序不会合并两份数据库，也不会删除原插件。旧版内核及事件库另按[旧库迁移](https://github.com/zw8388527-ml/LumaThesis/blob/main/MIGRATION.md)预演和导入。
4. 在 `Doctor.cmd` 核对版本、程序路径与配置目录，确认原任务可见后再恢复正常使用。自定义 MCP 配置需改用新版程序和工具名。请勿同时用两个版本写入同一目录。书目开机任务需明确重新登记。

## 手动安装和管理

在解压目录使用 PowerShell。以下示例采用自定义目录，所有命令都要使用相同的 `--dest`。双击脚本使用默认目录。仅部署本地文件时省略 `--activate`，之后可以执行 `plugin activate`。注册操作通过 [Codex 本地插件市场](https://developers.openai.com/plugins/build/plugins) 完成。

```powershell
$dest = "$env:LOCALAPPDATA\LumaLab\Plugin"
$profile = "$env:LOCALAPPDATA\LumaLab\Profile"
.\lumathesis.exe plugin check .\edition.json
.\lumathesis.exe plugin install --dest "$dest" --profile-root "$profile" --manifest .\edition.json --activate
.\lumathesis.exe plugin doctor --dest "$dest"
.\lumathesis.exe plugin launch --dest "$dest"
```

另开一个 PowerShell 窗口，设置相同的 `$dest`。启动工作台后可使用以下命令。

```powershell
.\lumathesis.exe plugin web-status --dest "$dest"
.\lumathesis.exe plugin stop --dest "$dest"
```

版本目录中包含 `.agents/plugins/marketplace.json`、`plugins/lumathesis/.codex-plugin/plugin.json`、`plugins/lumathesis/.mcp.json` 和七个技能目录。安装时写入本机绝对路径，之后不应移动它们。插件内六个论文技能带有命名空间。需要单独安装到其他宿主时另用 `lumathesis skills install <目录>`。

其他 MCP 客户端可直接执行 `lumathesis.exe plugin mcp --dest <安装目录>`，或将 `plugin doctor` 返回的 `executable` 用作程序，依次传入 `mcp`、`--profile-root` 和返回的 `profile_root`。协议为标准输入输出，每行一条 JSON 消息。默认目录也可以使用 `MCP.cmd`。

## TeX 与书目

进入已导入书目的工作目录后可用 PowerShell 调用程序。下例中 `$lt` 是已安装的 lumathesis.exe 绝对路径。第一个命令只核对已有快照，第二个命令在前台每小时联网核对一次已批准的地址。用 Ctrl+C 停止。

~~~powershell
& $lt biber-refresh runtime.tex --output local.tex --pins pins.json
& $lt biber-refresh runtime.tex --output local.tex --pins pins.json --allow-network --watch-seconds 3600
~~~

也可启动独立后台进程。以下命令分别用于启动、查看和停止，建议在更新或卸载程序之前先停止所管理的任务。这些命令仅控制本次进程，不会登记启动任务。

~~~powershell
& $lt biber-watch start runtime.tex --output local.tex --pins pins.json --allow-network --watch-seconds 3600
& $lt biber-watch status --output local.tex
& $lt biber-watch stop --output local.tex
~~~

如需书目更新后同时生成 PDF 与 Word，请在上述启动命令中加上 `--rebuild --allow-engine`。只有在信任原稿及书目新内容时才启用。新的文档保存在独立的版本目录，路径见状态记录中的 `last.build`。若要在开机或用户登录时由任务计划程序启动，请按[自启说明](https://github.com/zw8388527-ml/LumaThesis/blob/main/STARTUP.md)配置。在程序升级或卸载前先停止监听并取消旧任务，升级后重新审核程序和参数并登记。

若要允许相同来源发布与已固定摘要不同的内容，需额外指定 `--follow-updates`。详见[书目版本和恢复](https://github.com/zw8388527-ml/LumaThesis/blob/main/BIBER.md)。[运行时条件](https://github.com/zw8388527-ml/LumaThesis/blob/main/RUNTIME_TEX.md)依赖本机 Tectonic 及缓存，处理 biblatex 还需匹配的 Biber，导出 Word 需要 Pandoc。这些工具需另行准备。以下程序更新功能与书目更新相互独立。

### Windows 字体配置

使用独立版 Tectonic 时，如果环境中没有设置 `FONTCONFIG_FILE`、`FONTCONFIG_PATH` 或 `FONTCONFIG_SYSROOT`，LumaThesis 将为单个排版进程提供临时的 `fonts.conf`，让 Fontconfig 查找 Windows 系统字体并写入临时缓存。该配置也适用于 LocalService。程序不会修改系统字体目录或用户环境变量。使用自定义配置时，请确认运行账户能读取配置和字体。

### 在独立测试机核实重启

从[对应版本源代码](https://github.com/zw8388527-ml/LumaThesis)的根目录运行 `scripts/biber-reboot.ps1`。按[准备、检查与清理步骤](https://github.com/zw8388527-ml/LumaThesis/blob/main/STARTUP.md)保管测试 ID。脚本不重启电脑。登录触发、手动运行任务和实际重启的结果分别核实。

## 在线更新

Windows x64 通过系统自带的 `curl.exe` 访问[固定的 LumaThesis 发布频道](https://raw.githubusercontent.com/zw8388527-ml/LumaThesis/main/distribution/channel.json)。使用 `Install.cmd` 或 `plugin install --manifest .\edition.json` 安装后，程序立即在后台检查一次。之后在启动插件工作台和已安装的 MCP 时检查是否已过 24 小时。MCP 检查在后台运行。未安装常驻服务，也不会发送论文、任务目录或审稿数据。

发现新版后，程序仅接受同库内固定路径的 Windows x64 ZIP。下载时要求 HTTPS，拒绝重定向。激活前核对发行序号、文件大小、ZIP 与程序的 SHA-256、PE 平台、版本标记及清单中每个文件的大小和 SHA-256。相同版本不重复安装，版本冲突和降级会被拒绝。更新前核对内置公钥对应的 Ed25519 频道签名、程序内嵌的 Authenticode 签名和预置的发布证书。

工作台正在使用时暂缓升级。离线、校验失败或无法激活时，保留当前安装供继续使用。可在关掉工作台后手动重试。手动安装未传清单、回退和其他操作系统默认不自动联网。使用自定义目录时，给以下命令增加 `--dest "$dest"`。

```powershell
.\lumathesis.exe plugin check-updates
.\lumathesis.exe plugin verify-update
.\lumathesis.exe plugin upgrade
.\lumathesis.exe plugin auto-update off
.\lumathesis.exe plugin auto-update on
.\lumathesis.exe plugin preflight
```

`check-updates` 只读频道。`verify-update` 只下载并校验，适合其他平台检查发布完整性。`upgrade` 执行升级。`preflight` 按自动更新开关和检查间隔执行。`doctor` 输出的 `updates` 包含开关、上次自动检查的 Unix 时间和已安装的最高版本序号。

在离线环境中，把 `channel.json`、`channel.json.sig` 与对应的版本化 ZIP 放在同一个目录。从独立可信来源获取频道文件本身的 SHA-256，在 `check-updates`、`verify-update` 或 `upgrade` 后追加 `--channel .\channel.json --sha256 <频道的64位小写十六进制摘要>`。该选项只读取本地文件，不会改变自动更新地址。

## 手动更新、回退和卸载

先保存任务并用 `Stop.cmd` 停止工作台。更新和回退后重新打开 Codex 对话。使用自定义目录时，请在下表命令中加入 `--dest "$dest"`。

| 目的 | 默认目录入口 | 命令 |
| --- | --- | --- |
| 手动安装新版或修复当前版本 | 在已核验的新包中运行 `Update.cmd` | `lumathesis.exe plugin update --manifest .\edition.json` |
| 回退 | `Rollback.cmd` | `lumathesis.exe plugin rollback` |
| 取消 Codex 注册 | 通过命令行操作 | `lumathesis.exe plugin deactivate` |
| 注册已安装的版本 | 通过命令行操作 | `lumathesis.exe plugin activate` |
| 卸载 | `Uninstall.cmd` | `lumathesis.exe plugin uninstall` |

手动 `update` 使用运行该命令的本机程序，可重装同版。安装前会检查同名市场是否已经属于其他安装。更改前会核验已安装文件，发现本地改动后停止。如果 Codex 注册或写回安装记录失败，程序会尝试恢复上次的注册。

卸载会取消受管理的注册并停用插件，保留任务目录、独立安装的技能、版本文件和最近一次备份指针。卸载后可运行 `plugin rollback` 恢复文件，再运行 `plugin activate`。保留的旧版本会占用磁盘空间。若确定不再需要回退，完整卸载后可以另行清理专用 Plugin 目录。请保留 Profile 目录。

## 自行构建

在 Windows x64 的 Rust 开发环境中从仓库根目录执行以下命令。打包器也能在其他平台处理已交叉编译的 Windows x64 程序。输出 ZIP 必须是新文件。

```powershell
cargo test --locked
cargo build --release --locked
.\target\release\lumathesis.exe plugin pack --exe .\target\release\lumathesis.exe --output .\LumaThesis-windows-x64.zip
```

上例只打本地测试包。正式频道要求先签名 EXE，再用 `plugin pack --exe 已签名的程序 --output .\distribution\LumaThesis-0.12.0-windows-x64.zip --channel-output .\distribution\channel.json` 生成频道。按[发布签名流程](https://github.com/zw8388527-ml/LumaThesis/blob/main/SIGNING.md)签署频道，与版本化 ZIP、`channel.json` 和 `channel.json.sig` 一同提交。稳定版本的三段数字各占三位，0.12.0 的序号为 12000。请为每次发布使用新版本号。只需要便携包时，可省略 `--channel-output` 并自定 ZIP 文件名。

开发者可在 Windows x64、PowerShell 7.2 或更新版上运行以下冒烟测试。脚本自动构建，使用临时安装目录和任务目录，检查 ZIP、工作台、MCP 握手与健康工具、更新、回退和卸载。不会注册到真实的 Codex 账户。

```powershell
pwsh -NoProfile -File .\scripts\windows-smoke.ps1
```

已有可执行文件时可加 `-Exe .\target\release\lumathesis.exe`。其他系统可分别用 `-Exe` 和 `-WindowsExe` 指定本机程序与交叉编译的 Windows 文件。此模式检查 Windows ZIP，并在本机运行工作台和 MCP，不验证 Windows 运行时。
