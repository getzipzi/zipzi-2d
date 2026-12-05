# 计划索引

- **编辑器默认布局**（已实施）。Modeling 与 Animation 独立恢复布局和视口，Live2D 与 Spine 分别提供两个工作区的默认面板组合。[布局设计与验收](editor-workspace-layouts.md)
- **Animation 工作区交互重构**（已实施）。在当前姿势打键或修正模型蒙皮绑定，按对象字段和参数组织 Timeline，并联动画布、Tree、Parameters 与 Properties。[交互设计与验收](animation-workspace-interaction.md)
- **骨骼轨道的贝塞尔曲线编辑**（待实施）。在时间轴编辑 Spine 控制点，保留原有播放结果，区分可编辑贝塞尔与旧采样折线。[设计与验收](bone-bezier-authoring.md)
- **Spine 附件、动画与资源的导入保真度**。记录 2026-11-26 的导入与保存重开对照，涵盖链接网格、物理轨道、事件音频和图集采样。[导入样例与差异](spine-attachment-import.md)
- **Spine 骨骼继承模式关键帧**（待实施）。支持动画中切换骨骼继承模式，覆盖导入、约束求值和原生工程保存重开。[设计与验收](spine-bone-inherit-timeline.md)
- **Spine 裁剪与 Cubism 蒙版**（渲染方案评估）。说明两种格式如何确定裁剪范围，以及 Spine 复用 GPU 蒙版前需要对照的像素结果、耗时和纹理内存。[裁剪语义与验证项](spine-cubism-clipping.md)

历史设计与实施记录见[计划归档](../archive/plans/)。
