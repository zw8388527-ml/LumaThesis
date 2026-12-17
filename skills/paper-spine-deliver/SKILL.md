---
name: paper-spine-deliver
description: Render, inspect and package an existing scientific paper with requested Word, PDF, LaTeX or other editable sources, bibliography and figures.
---

# PaperSpine Delivery

Resolve the actual manuscript source, current figures, target document type and user-selected formats. Use [manuscript format](../paper-spine/references/manuscript-format.md) and [publication surfaces](../paper-spine/references/publication-surface.md). Use the current official venue instructions when a venue is specified. Generate the requested formats from coherent sources, preserve references and figure assets, and inspect the real output pages. Fix misplaced figures, broken references or source dependencies where possible and rebuild affected formats.

For TeX layout, use the supplied class, template and venue-specific rules with `quilltrace publication-cycle layout SPEC MAIN OUTPUT` or `paperspine_layout_journal`. Check the resulting source and receipt before compiling, and inspect the rendered pages independently. For biblatex, use a matching local Biber version and check the actual bibliography in the rebuilt PDF and Word output. For an existing journal profile, use `quilltrace publication-cycle profile-check PROFILE` and `quilltrace publication-cycle rules-check PROFILE MAIN --phase writing` or the task-scoped `paperspine_audit_journal`. Run the final check with `--phase final --plan PLAN` and the actual rendered PDF for page limits. Review every blocking finding before `quilltrace publication-cycle assemble PROFILE PLAN FOLDER`. Confirm that the required child TeX files, figures and bibliography are explicitly approved for inclusion. For legacy project edits, retain the project hash from manuscript status and recheck the rebuilt products before confirmation.

Deliver local links to the rendered paper and usable editable sources. Include the necessary bibliography, figure files and instructions for building the paper. If a ZIP was requested, check its contents and that its sources and assets open after extraction. Include authorized shareable files; keep private inputs outside that package. Report concretely missing formats, evidence or author details. External submission requires the user's authorization.

See [QuillTrace installation](../paper-spine/references/installation.md) for manual skill management.
