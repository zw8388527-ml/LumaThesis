# 本地自动制图与候选评审

QuillTrace 使用 Rust 读取真实数值和明确给出的流程步骤，输出可编辑的 SVG、矢量 PDF 和 PNG 预览。整个过程在本机完成。制图无需 Python 或浏览器，需要安装可覆盖图中文字的系统字体。评分给出候选顺序和检查依据，稿件是否采用一张图仍由原审批流程决定。

## 跑一次数据图

在仓库根目录运行以下命令。Windows 上也可以将 `quilltrace` 换为 `.\quilltrace.exe`。

```sh
quilltrace figmirror generate drawings --data examples/pairs.csv --x split --y baseline,treatment --title "Score by evaluation split"
quilltrace figmirror check drawings
quilltrace figmirror rank drawings
```

打开 `drawings/candidates/F1/B/figure.png` 就能查看同一组内的配对点。A 采用从零开始的分组条形图，B 展示组内观测点，只有两列数值时才连接同组的两个点。C 按最后一列降序排列，并列出各列数值和相对零点的条形。列顺序由 `--y` 指定。三个版本均保留每次观测的分组和原始数值，不补缺失值、不做隐式统计。图中极长数值使用科学计数法，完整值保存在 `figure_spec.json` 和 SVG 图元的 `data-value` 中。

- `generate` 接受 `--id` 和 `--candidate-count 2`。上面的单文件命令默认生成三个候选。已有候选目录会保留，源数据变化时请指定新的输出目录。
- `check` 只读，核对源文件、请求、导出文件和版面记录。通过时退出码为 0，存在失败候选时为 1，无法读取任务或配置错误时为 2。
- `rank` 使用已有候选重新评估，更新 `ranking.json` 和 `review/review-data.json`。它不重新绘图。结果中的 `ranking` 按得分列出通过条件的候选，`candidates` 按 A、B、C 列出每一项的失败原因和指标。
- 可用 `--root 项目目录` 修改根目录。输入、配置、参考图和输出路径均相对于根目录，文件路径使用正斜线。不要把带有 `..`、符号链接或硬链接的文件作为输入。

## 批量任务和中文流程图

把下面的 JSON 保存为仓库根目录的 `plots.json`，运行 `quilltrace figmirror generate batch --config plots.json`。也可预先写好 `batch/figmirror.config.json`，直接运行 `quilltrace figmirror generate batch`。

```json
{
  "project_id": "evaluation",
  "candidate_count": 3,
  "review_mode": "manual",
  "quality_profile": "prototype",
  "figures": [
    {
      "figure_id": "F1",
      "figure_kind": "data",
      "title": "Score by evaluation split",
      "source_data": ["examples/pairs.csv"],
      "x": "split",
      "y": ["baseline", "treatment"],
      "final_size_context": {"physical_width_mm": 170, "render_dpi": 300}
    },
    {
      "figure_id": "F2",
      "figure_kind": "schematic",
      "title": "评测流程",
      "steps": ["数据抽取", "形成候选图", "生成对照报告", "独立审阅"]
    }
  ]
}
```

批次支持 1 至 16 幅图，每幅生成 2 或 3 个候选，JSON 配置默认 2 个。默认成图宽 170 mm，PNG 像素宽为宽度除以 25.4 后乘以 300，再四舍五入。PDF 和 SVG 同样按目标物理宽度生成。系统字体和回退字体可能改变排版，请按投递尺寸检查预览。

- 数据图支持一个 UTF-8 CSV 或 TSV，最大 2 MiB。首行是唯一列名，2 至 16 个独立分组，每组一行，1 至 4 列有限数值。省略列选择时第一列是分组，其余列都按数值读取。请自行明确各列单位，并确保适合共用坐标轴。
- 流程图接受 2 至 10 个顺序步骤，可用 `"source_data":["steps.json"]` 替换 `steps`，文件内容为包含 `steps` 数组的对象。三种布局依次为纵向、双列和交错。程序不从论文标题猜测模型结构。
- 可在图条目中增加 `"reference_assets":["reference.png"]`。支持 PNG 和受限的静态 SVG。参考图只用于计算墨迹分布与复杂度。不会执行脚本、请求网络或向图中嵌入参考图。含外部资源、活动内容或不支持元素的 SVG 会被拒绝。
- 栅格重建、自动推断未知模型结构和可编辑演示文稿需要额外制图。旧版任务会将无法自动绘制的请求留在 `awaiting_candidates`，可查看 `context.figmirror.deferred` 或 `generation_error`。已有人工候选仍可进入原审批流程。

## 组合图和独立面板

在仓库根目录可以直接运行 [三面板示例](examples/multipanel.json)。该示例使用 [配对数据](examples/pairs.csv)，在上方绘制一个横跨两列的分支示意图，下方分别展示逐组比较和数值散点图。

```sh
quilltrace figmirror generate composite --config examples/multipanel.json
quilltrace figmirror check composite
quilltrace figmirror rank composite
```

在 `composite/candidates/F1/A/` 查看 `figure.png`，或用矢量编辑器打开 `figure.svg`。需要单独引用一个面板时，可直接取 `panels/design.pdf`、`panels/comparison.svg` 或 `panels/relation.png`。每个面板都独立导出三种格式。独立 SVG 仅包含对应面板的图元，保留原尺寸、面板标号和可编辑文本。

### 放置面板

图的 `panels` 数组支持 1 至 8 个显式绘图面板。分别设置唯一的 `panel_id`、简短的 `title` 和 `chart`。默认按数组顺序使用 (a)、(b) 等标号，设置 `"label":"A"` 可切换为 (A)。填写了 `panel_count` 时必须匹配实际面板数，或使用 `"auto"`。`hero_panel` 应引用已声明的面板。

- 等分网格可省略 `layout`，默认按两列放置，最后一块自动填满余下列。
- 加权网格可写为 `"layout":{"mode":"grid","columns":[1.2,1],"rows":[0.64,1],"gap":22,"height":688}`。行列均支持正权重数组或整数轨道数。面板的 `grid` 为从 0 开始的 `[行,列,跨行数,跨列数]`。例如 `[0,0,2,1]` 纵跨两行，也可写为 `{"row":0,"column":0,"row_span":2,"column_span":1}`。
- 自由布局使用 `"mode":"free"`。每个面板的 `bbox` 为相对于标题下方可用区域的 `[左,上,宽,高]`，按 0 至 1 的比例填写。同一张图中所有面板使用同一种定位方式。
- 画布宽 960 个 SVG 单位，`height` 是含标题的总高，范围为 285 至 2400。面板至少需要 230 × 175 个单位，图例、标签较长时应预留更多空间。图框重叠、越界、重复标号或缺少指定位置都会阻止生成。文字重叠、字号过小、文字越界会在渲染后的质量检查中报告。

下面的自由布局示例可保存为 `free.json`，在仓库根目录运行 `quilltrace figmirror generate free --config free.json`。各面板共享一个表格，显式指定各自的数据列。

```json
{
  "project_id": "free-layout",
  "figures": [{
    "figure_id": "scores",
    "figure_kind": "data",
    "title": "Split comparison",
    "source_data": ["examples/pairs.csv"],
    "layout": {"mode": "free", "height": 700},
    "panels": [
      {"panel_id":"values", "title":"Observed scores", "bbox":[0,0,0.48,1], "chart":"heatmap", "x":"split", "y":["baseline","treatment"]},
      {"panel_id":"plot", "title":"Paired values", "bbox":[0.51,0,0.49,0.48], "chart":"scatter", "x":"baseline", "y":["treatment"]},
      {"panel_id":"groups", "title":"Baseline", "bbox":[0.54,0.52,0.46,0.48], "chart":"bar", "x":"split", "y":["baseline"]}
    ]
  }]
}
```

### 选择图形类型

| `chart` | 显示内容 | 数据约束 |
|---|---|---|
| `auto` | 候选 A 显示分组柱，B 显示点，C 显示带数值的热图 | 各候选复用相同的原始观测 |
| `bar` | 分组柱形，含零基线 | 每组一行 |
| `dot` | 各组内并排的点 | 每组一行 |
| `heatmap` | 色块附数值，正负值使用不同颜色 | 需要足够空间显示各单元格 |
| `scatter` | 按真实横纵数值定位 | 数值横轴允许重复，最多 128 行 |
| `line` | 按来源顺序连线 | 数值横轴严格递增，类别横轴按行等距排列，最多 128 行 |
| `schematic` | 有向图，保留节点、文字与连接关系 | 传入 `nodes` 和 `edges`、顺序 `steps` 或单个 JSON 文件 |

各面板可指定自己的 `source_data`，每个面板使用一个文件。图级 `source_data` 只有一个输入时，未指定文件的数据面板继承该文件。图级列选择 `x` 和 `y` 同样允许面板覆盖。图级声明的全部文件都必须有实际引用。固定图型时，候选保留所选图型与数据，仅调整配色、符号及图框。点可能因相同或相近坐标而重叠，程序不会对观测位置添加随机偏移。

示意图节点包含唯一的 `id`、`label` 和可选的 `shape`，支持 `rect`、`ellipse`、`diamond`。每条边的 `source` 和 `target` 引用同一面板的节点 ID。支持 2 至 24 个节点和 1 至 48 条边。默认按有向无环图的深度自动分层，可用 `direction` 指定从左到右的 `LR` 或从上到下的 `TB`。需要自由位置或环路时，为所有节点提供相对于面板内容区的归一化 `bbox`。边的 `via` 可指定最多 8 个归一化折点，如 `[[0.8,0.94],[0.2,0.94]]`。程序检查端点、节点重叠和连线穿越无关节点的情况。复杂交叉和多条边共线时仍需目检。

### 追踪来源与审批

`panel_manifest.json` 中的 `bbox` 是组合 SVG 的实际坐标，另含每块的来源摘要、图型、检查计数、文字与像素指标和独立导出的 SHA-256。`figure_spec.json` 保留分面配置、数据行、节点边和布线路径。`check` 与 `rank` 会校验独立面板文件。任一面板质量检查失败或文件被替换，该候选不能进入通过名单。

MCP 直接使用相同的 `config`。确保所有输入均在任务工作区内，并按实际位置修改 `source_data`。旧版 `figure_requests.json` 还须保留交接要求的图级科学字段和每块的 `question`、`role`、`evidence_anchor`、`intended_reading`。通过 `quilltrace5_advance` 生成并送审后，可在决策的 `panel_decisions` 中引用对应的 `panel_id`。候选文件的生成不会替代 Web 确认。

## 读懂分数

`candidate.json` 记录输入 SHA-256、图形请求摘要、导出摘要与候选策略。`authoring_report.json` 和 `panel_manifest.json` 供制图工作流使用。`layout_report.json` 记录成图字号、文字越界、重叠、墨迹占比、暗色墨迹比例、光学重心和参考对比。每个 `weighted_scores` 值是单项得分乘相应权重。总分使用未单独舍入的乘积求和，最后保留两位小数。

| 维度 | 权重 | 原生候选的计算依据 |
|---|---:|---|
| 科学完整性 | 22% | 对照输入检查每个图元记录的数值或步骤，必须准确匹配。结论、单位和因果关系仍需作者核查 |
| 易读性 | 13% | 目标物理尺寸下的最小字号和文字几何检查 |
| 可编辑性 | 12% | 保留 SVG 文字，检查命名图层 |
| 构图 | 13% | 墨迹重心的平衡程度和有内容的网格占比，受布局分数上限约束 |
| 视觉表现 | 10% | 暗色墨迹占比和重心平衡的加权值 |
| 参考学习 | 10% | 将墨迹分布的相似度与 45 分的目标值比较，相似度过高会触发独立限制 |
| 参考复杂度 | 12% | 与参考图对比有内容的网格占比，达到参考密度时封顶 |
| 一致性 | 8% | 同一批标签有无重叠或越界 |

原生绘图使用 24 × 24 网格，比较各格扣除白底后的墨迹强度。相似度为各格强度最小值之和除以最大值之和，再乘以 100。多张参考图取最高相似度，默认高于 88 分即淘汰，可用 `reference_guard.maximum_similarity` 调整。无参考时两个参考维度各取中性值 50 分。指标用于发现版面问题，不能证明科研结论成立或保证刊物接收。

`manual` 只推荐，`auto` 只在通过检查、最高分达到 82 且领先至少 4 分时选出首选项。可通过 `auto_accept.minimum_score` 和 `auto_accept.minimum_margin` 调整。自动模式默认要求外部视觉评审。真实评审完成后，可在候选目录提供 `visual_judge.json`，其中应含 `reviewer`、`status` 和 `png_sha256`，后者必须匹配当前 PNG。若只在原型阶段比较机器测量，可显式配置 `"auto_accept":{"require_visual_judge":false}`。此设置不会授权修改论文。

`publication` 模式还检查参考拆解、复杂度审核与视觉对比。直接矢量流程图需另有架构说明、源验证、矢量蓝图检查和渲染反馈。程序不会替作者填写这些评审记录。`redesign` 和 `improve` 要求提供原图 `current_figure`，默认保留原图，再由独立审阅者判断是否替换。缺少外部复核时不自动宣称新图优于原图。

## MCP 与旧版审批

任务工作区内先放置数据文件，例如 `paper/pairs.csv`。调用 `quilltrace_generate_figures` 时，将下面示例里的任务标识和版本号换成 `quilltrace_get_task` 返回的当前值。

```json
{
  "request": {
    "task_id": "draft",
    "command_id": "draw-v1",
    "expected_version": 1,
    "payload": {
      "job_id": "plot",
      "config": {
        "review_mode": "manual",
        "figures": [{
          "figure_id": "F1",
          "figure_kind": "data",
          "source_data": ["paper/pairs.csv"],
          "title": "Split comparison"
        }]
      }
    }
  }
}
```

返回的 `last_figure_job` 指向 `paper/figure-candidates/job-plot`。使用 `quilltrace_rank_figures` 和参数 `{"task_id":"draft","job_id":"plot"}` 可以只读复查。要请求采用某张图，请使用任务的图形决策流程，并附上候选目录中的 PNG 供审阅。

旧版 `quilltrace5_advance` 在完成 `figure_requests.json` 交接后尝试自动制图，跳过保留和省略的图。准备好候选会进入 `awaiting_review`。`quilltrace5_record_decision` 会重新核对生成清单、原始数据和实际导出，再向同一配置目录下的 Web 工作台提出审批。用户确认后重放相同请求，才会写入选图结果并组装正文资源。源数据或文件发生变化时需重新生成和送审。
