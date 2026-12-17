# 为 Biber 导入并自动更新远程文献库

`quilltrace biber-import` 将指定 TeX 文件中的远程 `\addbibresource` 改写到新的同目录 TeX 文件。导入前请审核 URL 和文献内容，从可信渠道取得原始文件的 SHA-256。缺少摘要、内容变动或地址未获批准时会停止。普通的稿件读取、修改、撤回和编译不会触发下载。

## 复现实例

将 [示例目录](examples/remote-biber/) 的 `remote.tex` 和 `pins.json` 复制到同一空目录。样稿含有条件分支，引用键 `fixture` 指向一条**虚构的测试文献**。在该目录运行以下命令。

```sh
quilltrace biber-import remote.tex --pins pins.json --output local.tex --allow-network
quilltrace biber-import remote.tex --pins pins.json --output local.tex
```

首次运行会通过系统 curl 访问指定的 HTTPS 地址。第二次运行仅使用已有文件，重新检查摘要及输出。若已有可信的原始文献库，也可将它按下表中的命名规则复制到此目录，跳过首次联网操作。

| 文件 | 作用 |
| --- | --- |
| `remote.tex` | 保留原稿，便于更新引用或复核原始地址。 |
| `local.tex` | 可编辑的新稿，远程声明已指向同目录中的本地文献库。 |
| `qt-bib-<小写 SHA-256>.bib` | 原始 UTF-8 字节快照。项目每次加载时核对文件名中的摘要，修订界面只读。相同内容复用一份快照。 |
| `local.biber.json` | 记录输入和输出的文件名及摘要，并把每个获准 URL 映射到快照、字节数和 SHA-256。 |

要通过 [多文件稿件流程](TEX.md) 生成 PDF 和 Word，可直接在任务的 `out/final_paper` 中运行导入，并将 `manuscript.source_file` 设为 `out/final_paper/local.tex`。PDF 用本地 Tectonic、biblatex 和匹配版本的 Biber 重建。Word 使用 Pandoc citeproc。修订中的 `build.biber.sources` 可按 SHA-256 与导入回执交叉核对。只有源文件导入时无需安装 TeX 或 Biber。

## 使用自己的文献库

`pins.json` 是按完整 HTTPS URL 索引的 JSON 对象。可参考 [样例](examples/remote-biber/pins.json)。摘要以原始字节计算，注意 Git 检出时改变换行符也会影响摘要。优先采用带完整提交哈希的不可变地址。

- 支持 `\addbibresource[location=remote]{https://…}` 和省略 `location=remote` 的形式。可保留 `datatype=bibtex`、`glob=false` 和普通的字母数字标签 `label`。工作目录中的本地文献声明保持原样。
- 一次处理一个 TeX 文件中的字面声明，跳过注释与常见逐字环境。为允许稿件离线切换分支，条件分支中出现的所有远程声明都要在清单里逐个批准，包括当前未启用的分支。不会运行宏来构造网络地址，也不会自动下载子稿的远程资源。若声明位于子稿，请先移到主稿导言区。
- 要改换地址或合入自己的稿件修改，请重新审核并使用新输出文件名导入。仅需跟踪原有网址的内容变更时，使用下文的 `biber-refresh`。导入不会覆盖有改动的输出、回执或快照。修改快照内容时可先复制为常规 `.bib`，修改本地 TeX 引用后重新读取任务状态。请同时保管原始稿件和导入回执，以便查证文献来源。
- 一份清单最多 16 个 URL，单份文献库最多 4 MiB，不重复的总量最多 16 MiB。拒绝重复或未使用的 URL、无效 UTF-8、文献前导代码 `@preamble` 和已知 TeX 文件操作。摘要可验证内容是否发生变化。编译前仍需确认资料来源可靠并审核内容。

## 网络限制

导入、单次刷新与后台监听都默认离线。显式指定 `--allow-network` 后，导入命令仅下载缺失的快照，刷新命令每轮重新请求每个批准的地址。请求使用系统 curl，限定 HTTPS 标准端口、ASCII 小写域名和字面路径。拒绝明文 HTTP、用户凭据、自定义端口、查询串、片段、转义路径及重定向。直接连接时限定公网 IPv4，先检查解析结果，再固定连接 IP、验证 HTTPS 域名证书并要求 HTTP 200。网络请求不使用环境代理或 curl 配置文件。

如果管理员确认当前可信网络使用 Fake-IP DNS，可额外指定 `--allow-github-fake-ip`。该选项需要同时传入 `--allow-network`。仅当地址为 `https://raw.githubusercontent.com/所有者/仓库/40位小写十六进制提交哈希/路径.bib` 时才允许解析到 `198.18.0.0/15`。分支名、普通局域网、回环和链路本地地址均不适用。此模式仍核对 HTTPS 证书和连接 IP。固定摘要时还要求内容与批准的摘要一致。普通网络无需此选项。

## 单次刷新和自动更新

先用 `biber-import` 生成基线，保留原始 TeX、导入回执、快照和授权清单。管理刷新期间请保持 `local.tex` 由程序生成。可复制一份另行编辑。以下命令可分别执行。

~~~sh
quilltrace biber-refresh remote.tex --pins pins.json --output local.tex
quilltrace biber-refresh remote.tex --pins pins.json --output local.tex --allow-network
quilltrace biber-refresh remote.tex --pins pins.json --output local.tex --allow-network --follow-updates
~~~

| 方式 | 行为 |
| --- | --- |
| 默认离线 | 校验当前稿、对应回执与书目快照，返回 `verified`。`matches_pins` 单独报告本版书目摘要是否等于当前授权清单，离线核对不判断线上是否更新。 |
| `--allow-network` | 按原网址重新读取每一份书目。任何 SHA-256 不匹配都会停止。若要人工批准新摘要，先独立核对新内容，更新同一组 URL 的 `pins.json`，再执行一次。 |
| 加上 `--follow-updates` | 明确授权信任这些**相同的 HTTPS URL** 持续提供新内容。启动时的摘要清单须与初次导入或当时活动版本相符。后续允许内容改变，自动计算并记录新 SHA-256，不会改写 `pins.json`。应只给可信来源授权，核对书目后再编译。 |

示例使用固定的 GitHub 提交，正常情况下内容一直相同。跟踪会变动的文献库时，先使用实际发布者的稳定 HTTPS 地址和已核实的初始摘要执行导入。网络权限只对本次运行及其显式启动的后台进程有效。

### 在前台定时监听

~~~sh
quilltrace biber-refresh remote.tex --pins pins.json --output local.tex --allow-network --follow-updates --watch-seconds 3600 --cycles 24
~~~

启动后立即检查。随后每次完成后等待指定时间（30 到 604800 秒）。`--cycles` 是包含首次的正整数，省略则持续到按 Ctrl+C 或进程终止。去掉 `--follow-updates` 可以定时检测摘要偏离并阻止替换。程序不安装系统服务，也不在稿件加载时触发联网。

每轮向标准输出写一行 JSON。网络检查成功时 `updated` 表示切换版本，`unchanged` 表示内容未变化。失败保留现有稿件并输出 `error`。连续失败后的间隔变为基准的 2、4、8 倍，之后维持 8 倍，成功即恢复原间隔。监听期间的授权地址、摘要清单和输入稿保持固定。若修改清单，需要停止后重新启动。每份本地输出使用进程锁，例如 `local.biber.lock`。同一输出同时只允许一个刷新、监听或恢复进程。退出会释放锁，锁文件可保留。

### 在后台自动更新

先按上文完成一次导入。下面的命令会**持续信任已批准的 HTTPS 地址提供新内容**。请先确定提供者可信，再运行第一条命令。命令返回后即可关闭终端。可以随时通过后两条命令查看状态和停止更新。

~~~sh
quilltrace biber-watch start remote.tex --pins pins.json --output local.tex --allow-network --follow-updates --watch-seconds 3600
quilltrace biber-watch status --output local.tex
quilltrace biber-watch stop --output local.tex
~~~

- 省略 `--follow-updates` 时仍会下载核对，但必须匹配固定摘要。再省略 `--allow-network` 时只定期检查本地快照和授权文件。三种模式共用相同的版本保护机制。可选的 `--allow-github-fake-ip` 遵循上文网络限制。
- 启动前，程序与后台进程分别核验原稿、授权清单、导入回执和当前版本。两次结果须一致。后台进程取得输出锁并获启动程序确认后立即检查，默认每次完成后等待 3600 秒，可设 30 到 604800 秒。失败时与前台监听采用相同退避策略。加 `--cycles 2` 即可在两次尝试后自动退出，省略时持续运行。
- 启动命令返回 `starting` 仅表示进程已就绪。使用 `status` 查看结果。`running` 通过本次运行专用的文件锁判断。后台进程启动后会交替进入 `checking` 和 `waiting`。等待时 `next_check_at` 给出预计下次检查时间。`last.status` 为 `verified`、`unchanged`、`updated` 或 `error`，成功时可从 `last.receipt` 读取当前书目清单，失败时检查 `last.error`。达到次数上限会标记为 `completed`，即使其中有失败也会结束。请复核 `history`。
- `stop` 对本次运行发出停止请求。进程在等待期间、下一次请求前和切换版本前检查请求。已经开始的下载可能要等到超时，已经完成的版本切换会保留。默认最多等 45 秒，可用 `--wait-seconds` 设置 1 到 600 秒。若超时，停止请求仍然有效，请稍后再查 `status`。正常停止显示 `stopped`，没有运行记录时显示 `inactive`。状态文件中记录的进程号仅供查看。
- `local.biber.watch.json` 保存最近一次运行的状态与最近 16 轮摘要。启动新一轮时会替换这份记录。错误摘要最长 640 个字符，可能含有来源地址。请将它和同目录的锁、停止请求文件保留在本地，避免运行期间编辑、同步或移走这些文件。后台进程异常结束后若状态仍在，查询会显示 `interrupted`。复核原稿和当前版本后可以重新启动。
- 后台进程使用当前用户权限，不会在登录或重启后自动启动。运行期间不自动重新加载更改的授权，不自动重建 PDF 或 Word。修改清单、恢复版本、移动目录或更换程序之前，请先停止该输出的后台进程。

### 核验和恢复

`revision` 是当前本地 TeX 的 SHA-256，`previous_revision` 与 `initial_revision` 分别标明切换前及初始版本。记录中的 `receipt` 给出当前对应的回执。初次导入仍用 `local.biber.json`，不同的新稿各有 `local.biber.<revision>.json`。回执中的 `sources` 列出新旧书目的 URL、文件名、字节数和摘要。

停止监听后，把下面的 `REVISION_SHA256` 替换成要恢复的 64 位摘要。恢复仅使用已有快照，既可以回到初始版本，也可以重新启用曾经接收过的新版本。

~~~sh
quilltrace biber-refresh remote.tex --pins pins.json --output local.tex --restore REVISION_SHA256
~~~

- 每次刷新先核对全部来源，再写入新的只读快照和独立回执。程序重新读取并验证磁盘内容，最后以同目录原子替换切换 `local.tex`。更新中断时可能留下尚未启用的快照和回执，重试会核对并复用。旧版内容始终保留，长期运行请关注磁盘容量并备份整个目录。
- 检查时若发现本地 TeX 被编辑、授权清单变化、同一来源缺少旧键、不同快照之间出现重复键或书目破损，程序拒绝激活新版本。若确实需要删键或合并书目，请人工复核引用后另行导入。请避免在切换版本时同时用其他编辑器写入同一个输出文件。
- 刷新额外检查常见 BibTeX 记录、注释、字符串声明、成对引号和花括号、字段重复和分隔符。每条记录至少一个字段，最多 512 个字段，总计最多 10 万个引用键。特殊标识符、外部非注释文字或复杂扩展语法可能被拒绝。结构检查无法验证文献真实性、元数据是否完整或所有 Biber 语义。
- 切换后原有 PDF 和 Word 保持原样。重新读取工程状态并按[稿件重建流程](TEX.md)生成新文档。使用运行时条件时，按[运行时说明](RUNTIME_TEX.md)把当前 `sources` 中的文件作为依赖传给引擎。
