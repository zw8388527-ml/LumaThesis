# QuillTrace Windows x64 插件

此包包含原生 Rust 可执行文件、本地 Web 工作台、MCP 服务、六个论文技能和工作台技能。插件使用自己的本地市场 `quilltrace-local`。与原项目的 Windows 包相互独立。无需系统 Python，文稿转换等可选功能仍需相应外部工具。

## 第一次使用

1. 从可信来源取得 ZIP，先在 PowerShell 中用 `Get-FileHash .\QuillTrace-windows-x64.zip -Algorithm SHA256` 与发布者提供的校验值核对。将压缩包完整解压到新的目录。包内清单可检查文件是否损坏，无法证明下载来源。
2. 双击 `Verify.cmd` 核对清单。只使用本地网页时，双击 `Launch.cmd`。浏览器将打开工作台。先保留命令行窗口。点击 `Stop.cmd` 可以停止当前用户的工作台。
3. 需要在 Codex 中使用技能和 MCP 时，先关闭工作台，确认 `codex plugin --help` 可用。双击 `Install.cmd` 安装并注册到当前用户的 Codex。打开新对话，使用 `$quilltrace:paper-spine-web` 进入工作台，或用 `$quilltrace:paper-spine` 处理论文。
4. 用 `Doctor.cmd` 核对安装文件、任务目录、版本和注册状态。网页仅监听本机，带访问凭证的链接请勿分享。文件和审核记录均留在本机。

默认安装目录为 `%LOCALAPPDATA%\QuillTrace\Plugin`。Web 和 MCP 共用独立的 `%LOCALAPPDATA%\QuillTrace\Profile`。为保护已有数据，请用新的 QuillTrace 任务目录。没有自动迁移旧版 PaperSpine 数据库的功能。

## 手动安装和管理

在解压目录使用 PowerShell。以下示例采用自定义目录，所有命令都要使用相同的 `--dest`。双击脚本使用默认目录。仅部署本地文件时省略 `--activate`，之后可以执行 `plugin activate`。注册操作通过 [Codex 本地插件市场](https://developers.openai.com/plugins/build/plugins) 完成。

```powershell
$dest = "$env:LOCALAPPDATA\QT-Lab\Plugin"
$profile = "$env:LOCALAPPDATA\QT-Lab\Profile"
.\quilltrace.exe plugin check .\edition.json
.\quilltrace.exe plugin install --dest "$dest" --profile-root "$profile" --manifest .\edition.json --activate
.\quilltrace.exe plugin doctor --dest "$dest"
.\quilltrace.exe plugin launch --dest "$dest"
```

另开一个 PowerShell 窗口，设置相同的 `$dest`。启动工作台后可使用以下命令。

```powershell
.\quilltrace.exe plugin web-status --dest "$dest"
.\quilltrace.exe plugin stop --dest "$dest"
```

版本目录中包含 `.agents/plugins/marketplace.json`、`plugins/quilltrace/.codex-plugin/plugin.json`、`plugins/quilltrace/.mcp.json` 和七个技能目录。安装时写入本机绝对路径，之后不应移动它们。插件内六个论文技能带有命名空间。需要单独安装到其他宿主时另用 `quilltrace skills install <目录>`。

其他 MCP 客户端可直接执行 `quilltrace.exe plugin mcp --dest <安装目录>`，或将 `plugin doctor` 返回的 `executable` 用作程序，依次传入 `mcp`、`--profile-root` 和返回的 `profile_root`。协议为标准输入输出，每行一条 JSON 消息。默认目录也可以使用 `MCP.cmd`。

## 更新、回退和卸载

先保存任务并用 `Stop.cmd` 停止工作台。更新和回退后重新打开 Codex 对话。使用自定义目录时，请在下表命令中加入 `--dest "$dest"`。

| 目的 | 默认目录入口 | 命令 |
| --- | --- | --- |
| 更新 | 在已核验的新包中运行 `Update.cmd` | `quilltrace.exe plugin update --manifest .\edition.json` |
| 回退 | `Rollback.cmd` | `quilltrace.exe plugin rollback` |
| 取消 Codex 注册 | 通过命令行操作 | `quilltrace.exe plugin deactivate` |
| 注册已安装的版本 | 通过命令行操作 | `quilltrace.exe plugin activate` |
| 卸载 | `Uninstall.cmd` | `quilltrace.exe plugin uninstall` |

更新会安装当前执行的版本。请自行核对目标版本号，未接入在线自动更新。安装前会检查同名市场是否已经属于其他安装。更改前会核验已安装文件，发现本地改动后停止。如果 Codex 注册或写回安装记录失败，程序会尝试恢复上次的注册。

卸载会取消受管理的注册并停用插件，保留任务目录、独立安装的技能、版本文件和最近一次备份指针。卸载后可运行 `plugin rollback` 恢复文件，再运行 `plugin activate`。保留的旧版本会占用磁盘空间。若确定不再需要回退，完整卸载后可以另行清理专用 Plugin 目录。请保留 Profile 目录。

## 自行构建

在 Windows x64 的 Rust 开发环境中从仓库根目录执行以下命令。打包器也能在其他平台处理已交叉编译的 Windows x64 程序。输出 ZIP 必须是新文件。

```powershell
cargo test --locked
cargo build --release --locked
.\target\release\quilltrace.exe plugin pack --exe .\target\release\quilltrace.exe --output .\QuillTrace-windows-x64.zip
```

开发者可在 Windows x64、PowerShell 7.2 或更新版上运行以下冒烟测试。脚本自动构建，使用临时安装目录和任务目录，检查 ZIP、工作台、MCP 握手与健康工具、更新、回退和卸载。不会注册到真实的 Codex 账户。

```powershell
pwsh -NoProfile -File .\scripts\windows-smoke.ps1
```

已有可执行文件时可加 `-Exe .\target\release\quilltrace.exe`。其他系统可分别用 `-Exe` 和 `-WindowsExe` 指定本机程序与交叉编译的 Windows 文件。此模式检查 Windows ZIP，并在本机运行工作台和 MCP，不验证 Windows 运行时。
