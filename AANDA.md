# 用 Astronomy & Astrophysics 9.4 模板编译与核验

`quilltrace aanda-build` 接受本地可信的 A&A TeX 稿件，使用独立提供的模板生成 PDF、冻结稿和 `runtime.json`。命令还会从 PDF 读回作者区、摘要和参考文献的位置。请在提交前继续做[期刊规则预检](VENUES.md)和人工版面复核。

## 准备模板

截至 2026 年 12 月 17 日，能核实的 [A&A 署名的 Overleaf 模板](https://www.overleaf.com/latex/templates/astronomy-and-astrophysics-template/ngdddtchkbcg)标注为 2026 年 3 月的 9.4 版，包含长作者列表的排版调整。可从 [A&A 作者中心](https://www.aanda.org/for-authors)或上述模板获取文件，并参阅[作者指南](https://www.aanda.org/doc_journal/instructions/aadoc.pdf)。请遵守原文件的授权条件。

本次核验时，作者中心的直接下载返回 HTTP 403。我们从 [arXiv 2610.07148v1](https://arxiv.org/abs/2610.07148v1) 和 [arXiv 2610.09933v1](https://arxiv.org/abs/2610.09933v1) 的公开 TeX 源码包分别提取类文件和行号宏包。两份副本逐字节相同。类文件内部版本是 9.4，内部日期为 2025/11/27。以下摘要来自这两份交叉核对的副本。仓库不打包期刊模板，命令也不会自动从网络获取它们。

| 文件 | SHA-256 |
| --- | --- |
| `aa.cls` | `79bc49e070cdb44a246c4536490dff7f4d5c447fa5ee752d6afb4fba4f03587b` |
| `linenoaa.sty` | `d674156fb82b8a880129201249ebc9b49d316c1b6a8a6e88ac16cbc93827b2e0` |

把这两个文件放入同一目录，例如 `aa94/`，用 `--template-dir` 指定。程序把 Windows 的 CRLF 换行统一为 LF，再校验摘要。只有校验通过的字节会写入临时编译目录。版本号相同但摘要不匹配时也会停止。请核对文件来源和版本，保留发行方原件。后续版本需单独适配和测试。

## 编译

请先安装可从 PATH 启动的 Tectonic 和 Poppler 的 `pdftotext`，准备好 Tectonic 对应版本的离线资源缓存，含 `txfonts`、`lineno`、`natbib` 以及稿件和版式所用的其他资源。审稿版还需要 `marginnote`。只有经过审核的模板及稿件才适合执行 TeX。命令使用 Tectonic 的 `--untrusted --only-cached` 模式，临时目录和输入检查无法取代系统级隔离。

从仓库根目录执行。两个输出目录都必须尚未创建。

~~~sh
quilltrace aanda-build examples/venues/astronomy.tex --template-dir aa94 --allow-engine --output regular
quilltrace aanda-build examples/venues/astronomy-longauth.tex --template-dir aa94 --allow-engine --output collaboration
quilltrace publication-cycle rules-check examples/venues/aanda.json examples/venues/astronomy-longauth.tex --rendered-pdf collaboration/astronomy-longauth.pdf --json
~~~

- [常规稿](examples/venues/astronomy.tex)使用五段摘要、通讯作者脚注和两个示例单位。
- [长作者稿](examples/venues/astronomy-longauth.tex)使用 `\documentclass[longauth]{aa}`，在 `\author` 里用 `\and` 分隔 11 位虚构作者。实测第一页列出前 8 位和参考文献，第二页列出全部作者、单位及通讯作者脚注，第三页为附录和示例表格。真实稿件页码由内容决定。
- 其他章节、图片等附件通过重复的 `--include` 显式授权，路径相对主稿。模板目录中的其他文件不会一并复制。使用本机已有缓存中的宏包时，需自行核实缓存来源。此命令核验 A&A PDF。Word 文稿和远程书目重建另见[书目说明](BIBER.md)。
- 冻结稿保留已选取的条件分支，输出目录不包含上述两个第三方文件。要从冻结稿再次生成 PDF，仍需提供相同的模板目录。

## 如何看报告

编译沿用[运行时 TeX 流程](RUNTIME_TEX.md)，要求两次独立跟踪、原稿和冻结稿的 PDF 摘要一致。最终日志须确认加载了 9.4 类和对应行号宏包。读回 PDF 时，如首页提示完整作者名单位于参考文献之后，程序还会检查是否确有后置的作者区。9.4 的长名单样稿在进入附录时排出完整名单。删除该样稿的附录后，单独运行 TeX 仍然能生成 PDF，却会丢失完整名单。程序检测到这种情形会停止，保留原稿。没有附录的真实稿件应按期刊指导安排长作者区，并人工检查完整名单。

| `runtime.json` 中的字段 | 含义 |
| --- | --- |
| `template.sha256` | 实际送入引擎的两个模板文件摘要 |
| `template.pdf.author_layout` | 普通作者区、仅将机构后置或将完整作者名单后置 |
| `template.pdf.references_page`、`full_author_list_page`、`correspondence_page` | 检出的标题或通讯脚注页码，从 1 开始，未检出为 null |
| `template.pdf.abstract_on_title_page`、`keywords_on_title_page` | 在第一页是否读到摘要及关键词标题 |
| `template.log_warnings`、`underfull_boxes`、`txfonts_aliases` | 最终日志中的前 40 条警告、欠满盒数量和已识别的字体映射 |

`txfonts` 的 T1 字体定义把部分粗体请求映射为同族的扩展粗体，并将部分无衬线斜体请求映射为同族倾斜字形。仅对本次核实的三种 `ssub` 映射和成对出现的字体信息单独计数。字体警告、其他未识别的替代、缺字、超宽盒、未解析引用及编译错误会阻止输出。样稿可见 UTF-8 引擎忽略 `inputenc` 的提示。不同引擎、资源版本和 PDF 文本编码会影响日志与读回结果。

页码检查依赖英文标题和可提取的文本。请人工核实每位作者的姓名、机构、邮箱、顺序和最终版式。稿件中所有演示数据、作者和联系方式均为虚构。

## 复测

设置 `QUILLTRACE_AANDA_DIR` 为模板所在目录的绝对路径，在准备好上述工具和缓存后运行。外部测试包括普通版、`onecolumn`、`referee`、`letter`、两种 `longauth` 布局，以及缺失完整名单和宏包被改动的反例。

~~~sh
cargo test --locked --test aanda_template -- --include-ignored
~~~
