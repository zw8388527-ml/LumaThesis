# 为 Biber 导入远程文献库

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
- 更新文献时重新审核地址和摘要，使用新输出文件名。导入不会覆盖有改动的输出、回执或快照。修改快照内容时可先复制为常规 `.bib`，修改本地 TeX 引用后重新读取任务状态。请同时保管原始稿件和导入回执，以便查证文献来源。
- 一份清单最多 16 个 URL，单份文献库最多 4 MiB，不重复的总量最多 16 MiB。拒绝重复或未使用的 URL、无效 UTF-8、文献前导代码 `@preamble` 和已知 TeX 文件操作。摘要可验证内容是否发生变化。编译前仍需确认资料来源可靠并审核内容。

## 网络限制

默认离线。只有显式指定 `--allow-network` 且本机缺少对应快照时才会联网。请求使用系统 curl，限定 HTTPS 标准端口、ASCII 小写域名和字面路径。拒绝明文 HTTP、用户凭据、自定义端口、查询串、片段、转义路径及重定向。直接连接时限定公网 IPv4，先检查解析结果，再固定连接 IP、验证 HTTPS 域名证书并要求 HTTP 200。网络请求不使用环境代理或 curl 配置文件。

如果管理员确认当前可信网络使用 Fake-IP DNS，可额外指定 `--allow-github-fake-ip`。该选项需要同时传入 `--allow-network`。仅当地址为 `https://raw.githubusercontent.com/所有者/仓库/40位小写十六进制提交哈希/路径.bib` 时才允许解析到 `198.18.0.0/15`。分支名、普通局域网、回环和链路本地地址均不适用。此模式仍核对 HTTPS 证书、连接 IP 和已批准的文件摘要。普通网络无需此选项。
