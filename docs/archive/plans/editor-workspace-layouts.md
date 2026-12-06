# 编辑器默认布局

2026-12-04 · Live2D 与 Spine 默认布局及验收约定。

## 重置布局

在系统菜单栏的「窗口」菜单中选择 **重置为 Spine 布局** 或 **重置为 Live2D 布局**。每条命令都会将当前窗口的 Modeling 和 Animation 一起恢复到相应的默认排列，并记住最近一次使用的预设。

应用预设后仍可拖动分隔条、切换面板标签和关闭面板。普通的工作区切换分别恢复 Modeling 和 Animation 上次离开时的排列。每个打开的文档分别保留两个视口的缩放、平移和显示选项。选择布局或打开资源面板标签本身不会切换动作或移动播放头。[布局与恢复](../../../crates/zipzi-editor/src/docking/layout.rs) · [视口导航](../../../crates/zipzi-editor-core/src/workspace/navigation.rs)

## 面板位置

画布始终居中，Properties 始终位于右上。表中同一格的多个面板共用标签组，第一项默认可见。

| 预设与工作区 | 左上 | 左下 | 右上 | 右下 | 底部 |
| --- | --- | --- | --- | --- | --- |
| Live2D · Modeling | Deformer Tree | Part Tree / Draw Order | Properties / Relations | Parameters | 画布与侧栏使用全部高度 |
| Live2D · Animation | Deformer Tree / Part Tree / Draw Order | Parameters | Properties，占满右栏 | | 左侧 Motions / Expressions / Physics，右侧 Timeline |
| Spine · Modeling | Bone Tree | Part Tree / Draw Order | Properties / Relations | Constraints | 画布与侧栏使用全部高度 |
| Spine · Animation | Bone Tree / Part Tree / Draw Order，占满左栏 | | Properties，占满右栏 | | 左侧 Motions，右侧 Timeline |

上方三列的默认宽度约为 22%、53%、25%。动画资源区与 Timeline 共用下方约 35% 的高度。两套预设的底部资源区均约占窗口宽度的 16%，为 Timeline 留出更多空间。Timeline 标题栏最右侧可收起或展开底部停靠栏。在 Animation 中可通过左栏的面板选择器切换层级树和 Draw Order。Spine 的 Constraints 可从面板菜单打开。

Animation 的 Draw Order 用于查看当前呈现帧并定位对象。基础绘制顺序与骨骼约束的创建、重排和删除在 Modeling 中操作。[绘制顺序](../../../crates/zipzi-editor/src/panels/document_panel/drawing.rs) · [Animation 交互](animation-workspace-interaction.md)

## 恢复与验收

- 首次使用且没有保存配置时使用 Live2D；已有合法的工作区布局继续恢复。用户选择预设后，两个工作区的旧排列都由新默认值替换，包括此前已保存但此刻未显示的工作区。
- 在 Modeling 修改左栏宽度，在 Animation 修改底部高度，来回切换并重新打开编辑器，检查两个尺寸分别恢复。建模时放大眼睛、动画时缩到全身，应用另一预设后两个视口仍保持各自取景。
- 从「窗口」菜单依次重置为 Spine 和 Live2D，检查两个工作区实际生效和持久化的布局，以及两种 Animation 预设左栏的标签顺序、默认标签和切换行为。
- 在 1440 × 900 和 1100 × 740 窗口中用真实模型检查面板位置。动画资源区和 Timeline 应左右相邻，位于画布下方。检查 Live2D 参数滑杆和 Spine 骨骼树在编辑动作时可见。[工作区交互测试](../../../crates/zipzi-editor/headless_tests/workspaces.rs) · [原生截图场景](../../../crates/zipzi-editor/acceptance/screenshots/dock_and_layout.rs)
