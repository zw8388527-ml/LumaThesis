---
name: paper-spine-figures
description: Design, render or revise publication figures and captions from actual study evidence. Use without a finished manuscript when the scientific question, sources and intended comparison are available.
---

# PaperSpine Scientific Figures

Identify the result or explanation the figure must convey. Open the real data, chosen existing figure and manuscript context when available. Use [scientific figure workflow](../paper-spine/references/scientific-figure-workflow.md) or, for a focused change, [figure revision decisions](../paper-spine/references/figure-revision-decisions.md). Preserve validated results and the current editable source.

Match layout and marks to the scientific comparison. When learning from a reference, look at the full figure and caption and map transferable structure to the real evidence. For data plots, show units, independent observations and meaningful uncertainty. For conceptual drawings, distinguish observations, literature-supported relationships and hypotheses. Use deterministic editable tools for data and source text. Review labels, composition and legibility in the final-size render.

For a local table with explicit columns, run `quilltrace figmirror generate JOB --data DATA.csv --x GROUP --y SERIES1,SERIES2 --title TITLE` under the project root. Use a fresh job for changed inputs. Use `--config FILE` for multiple figures or a schematic with explicit source-backed steps. For a composite figure, declare each panel’s data or directed edges and place it by grid coordinates or a bounding box. Inspect the combined figure and individual panels. Inspect the SVG, PDF and PNG previews, then run `quilltrace figmirror check JOB` and `quilltrace figmirror rank JOB`. In MCP tasks, use `paperspine_generate_figures` with the current task version and `paperspine_rank_figures` to recheck. Inspect failed gates and score margins. Preserve the author’s existing choices and obtain any required review before replacing a figure.

Deliver the actual vector or editable source, rendered output, and caption with panel meanings, definitions and warranted interpretation. Update links or text affected by a change when the request covers them. For a meaningful candidate choice, attach the actual figures for the user's review. Use the workbench's figure surface only when the user invokes the optional workbench.

See [QuillTrace installation](../paper-spine/references/installation.md) for manual skill management.
