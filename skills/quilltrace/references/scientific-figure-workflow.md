# 从来源数据制作可编辑科研图

## 固定输入

在干净的项目目录中准备 UTF-8 表格。核对表头、类型、单位、唯一标识和缺失。将筛选、汇总和换算步骤保存在图外可复核的文件里。绘图程序使用准备好的数值。不要让图形软件通过自动补零、平滑或截断决定科学含义。

以下演示使用虚构的长度复测记录。在同一目录将表保存为 lengths.csv，仅用于验证命令。正式工作使用实际项目数据。

```csv
specimen,first_mm,second_mm
K1,12.4,12.7
K2,10.9,10.8
K3,11.6,12.0
K4,13.0,13.2
```

## 一幅图的多个候选

```sh
quilltrace figmirror generate attempts --data lengths.csv --x specimen --y first_mm,second_mm --title "Length (mm)"
quilltrace figmirror check attempts
quilltrace figmirror rank attempts
```

首列指定观察对象，两列测量使用同一单位。查看各候选的 SVG、PDF、PNG 和输入记录。若要强调个体变化，检查每个对象是否能追踪两次读数。若读者主要查精确数值，选用可读的数字标注或表格。逐一确认候选保留相同分母、行数和方向。

## 两个自由定位的面板

这个示例将各对象读数与两列之间的关系并列。把 JSON 保存为 panels.json。bbox 中四个数依次为标题下可用区域内的左侧位置、顶部位置、宽度和高度，均为相对比例。

```json
{
  "project_id": "repeat-length",
  "candidate_count": 2,
  "review_mode": "manual",
  "figures": [{
    "figure_id": "Length",
    "figure_kind": "data",
    "title": "Repeated length measurements (mm)",
    "source_data": ["lengths.csv"],
    "hero_panel": "by_id",
    "layout": {"mode": "free", "height": 500},
    "panels": [
      {"panel_id": "by_id", "title": "Measurements by specimen", "bbox": [0, 0, 0.52, 1], "chart": "dot", "x": "specimen", "y": ["first_mm", "second_mm"]},
      {"panel_id": "joint", "title": "First and second readings", "bbox": [0.56, 0, 0.44, 1], "chart": "scatter", "x": "first_mm", "y": ["second_mm"]}
    ]
  }]
}
```

```sh
quilltrace figmirror generate panels-v1 --config panels.json
quilltrace figmirror check panels-v1
quilltrace figmirror rank panels-v1
```

每幅图可放置 1 至 8 个显式面板。共同对齐的布局可改用 grid 模式，在每个面板指定从零开始的行、列和跨越的行列数。预留图例、长标签及标号的空间。需要分开修改时检查候选目录中独立导出的 panels 文件及 panel_manifest.json。散点间的相关性无法单独证明两种测量一致，必要时另做差值分析。

## 绘制流程和机制

用 schematic 选择示意图。简单顺序使用 steps。分支结构为每个节点提供唯一 id、简明 label 和形状，用 source 和 target 确认边的方向。把假设与直接观测分开编码并写入图例。遇到环路或复杂路径时人工核对节点框和转折点，检查箭头是否意外指向中间节点。

## 识别需要改图的地方

- 先看自动检查发现的越界、重叠、低对比和缺失导出。排名用于缩小目检范围。要求独立审核时使用本次输出对应的真实审核记录。
- 把每一幅图缩到最终栏宽。用灰度和正常颜色分别查看。形状、线型或直接标注应能在缺少颜色时保留主要比较。检查负号、希腊字母、上下标和字体替换。
- 柱形比较检查零点，曲线检查断点和数值间距，热图核对刷色范围，散点核查遮挡。并列尺度不同时明确给出单位与转换理由。
- 记录每个未通过候选的具体原因。需要重新生成时使用新输出目录。将选定的图与[图件请求](figure-story.md)、[审核与数据绑定](figure-reference-mapping.md)和实际稿件对齐。
