# 生成交付文件并逐种回读

先确定当前源稿和目标格式，核实作者选定的内容、图表和书目。将本次使用的输入与输出放在不同目录。记录转换工具版本、模板、资源缓存和任何字体替代。只运行受信任且获准执行的本地模板、宏和过滤器。

## 从常规 Markdown 导出

```sh
lumathesis manuscript-export draft.md --output-dir reading --formats docx tex pdf --pdf-engine soffice
lumathesis word-guard reading/draft.docx --json
lumathesis visual-readiness-check --inspect-pdf reading/draft.pdf --json
```

示例使用本地 LibreOffice 生成 Word 的 PDF 阅读版，PDF 诊断需要 Poppler。需要 CSL、参考文献库或自定义 Word 样式时选择已安装的 Pandoc 并提供相应文件。缺少 PDF 引擎时可先导出 docx 和 tex，注明仍需渲染。

## 从 TeX 工程构建

1. 确认主文件、依赖清单和编译环境。静态检查可使用 `lumathesis latex-guard main.tex --bib references.bib --json`。使用多个书目或动态引用时另查实际编译产物。
2. 运行时条件影响内容的可信工程，可显式传入必要的依赖并保留新生成的工程副本。例如下列命令仅适用于已有 note.tex 的相应工程，需已缓存的 Tectonic 资源及可用的 Word 转换工具。
3. 区分离线书目快照与新的远程内容。使用 Biber 时检查本次实际读取的数据源、编译日志和生成的文献列表。书目发生变化后，先复核内容，再重新生成全部依赖文档。

```sh
lumathesis tex-resolve main.tex --include note.tex --output resolved --allow-engine --word
```

对照 runtime.json、实际 PDF、Word 和原稿查验分支、引文和公式。Word 分页与 TeX 可能不同。冻结的工程只代表记录中的那一次执行。

## 在实际交付尺寸检查

逐页查看标题、首尾行、窄栏、长公式、浮动图表、表注、书目和空白页。对照源稿回读关键数字、负号、单位及第一条和最后一条引文。检查字形、字体和页脚时保留渲染记录。自动检测给出候选问题，最终以目标页面和使用目的判定。检查失败时记录失败格式和解决方案，避免把旧版产物当成此次成功结果。

## 组织文件

普通论文目录可按已登记的相对路径选择需要交付的文件。期刊投稿按[刊物要求](target-journal-research.md)准备已核对的资料、源稿、阅读版、声明和计划。计划逐项对应文件与验证回执。下列命令针对具备这些输入的项目，使用新的输出位置。

```sh
lumathesis publication-cycle rules-check profile.json main.tex --phase final --plan plan.json --rendered-pdf main.pdf --json
lumathesis publication-cycle assemble profile.json plan.json local-submission --json
```

打开最终压缩包并与作者逐项确认需要上传的内容。另存[公开文件检查](publication-surface.md)中发现的限制及复核记录。生成本地包后保持待提交状态。
