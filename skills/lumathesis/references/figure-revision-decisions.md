# 选择、修订与保留图件

先检查数据和科学解释，再处理排版。画面再清晰，也无法纠正取错列、倒置的分组或遗漏的样本。

| 决定 | 使用条件 | 要保留的依据 |
| --- | --- | --- |
| keep | 当前编码、数据和成图均能准确回答问题 | 文件版本、通过的读数、实际插入页 |
| redesign | 科学问题和证据未变，读者容易误读 | 误读实例、变化的编码、前后预览 |
| create | 新问题、缺少必要证据展示或需要重新组织多幅图 | 新的图件请求、数据来源和面板分配 |

## 修订前留存

```sh
lumathesis preserve-figure-revision --paper-root paper --revision before-width-fix --file figures/length.svg --file data/lengths.csv
```

选择未占用的修订名。将涉及的图源、数据、配置和稿件插图位置记在同一条记录里。对旧版已经完成的审核注明适用的文件摘要。

## 比较与复验

```sh
lumathesis figure-layout-probe --svg new.svg --report layout.json
lumathesis figure-comparison --view previous old.pdf 1 --view revised new.pdf 1 --output comparison.pdf
```

使用相同物理宽度比较修改前后。记录哪一种读法得到了改善，以及是否引入新问题。SVG 中的文字已经转为轮廓时，文字几何检查会失去部分信息，需要人工查看最终稿。

配色或尺寸改变后重新检查预览及版面。数据、变换或解释范围改变后重新生成相关候选、依据记录与审阅结果。检查图号、正文、图注、补充材料和投稿预览。对尚未得到作者确认的推荐图标注为候选。
