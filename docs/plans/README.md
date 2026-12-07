# 计划索引

- **项目级架构重构方案**。原生 Editor 与协议共用草稿状态，工作区直接创建空白会话，SDK 执行时间轴事件编辑，Project 迁移旧骨架动作并为两种 Spine 导入提供图集转换。Core 统一遮罩关系并直接持有 CAN3 表情来源场景。[实施与后续方案](workspace-refactoring.md)
- **Core 建模与求值重构方案**（已实施）。统一顶点编辑，重构候选校验与缓存复用，迁移分组几何检查，并修正双骨 IK 与全图 ID 查重。[实施与验收](core-architecture-review.md)
- **骨骼轨道的贝塞尔曲线编辑**（待实施）。在时间轴编辑 Spine 控制点，保留原有播放结果，区分可编辑贝塞尔与旧采样折线。[设计与验收](bone-bezier-authoring.md)
- **Spine 附件、动画与资源的导入保真度**。记录 2026-11-26 的导入与保存重开对照，涵盖链接网格、物理轨道、事件音频和图集采样。[导入样例与差异](spine-attachment-import.md)
- **Spine 骨骼继承模式关键帧**（待实施）。支持动画中切换骨骼继承模式，覆盖导入、约束求值和原生工程保存重开。[设计与验收](spine-bone-inherit-timeline.md)
- **Spine 裁剪与 Cubism 蒙版**（渲染方案评估）。说明两种格式如何确定裁剪范围，以及 Spine 复用 GPU 蒙版前需要对照的像素结果、耗时和纹理内存。[裁剪语义与验证项](spine-cubism-clipping.md)
- **动画渲染与影片导出**（待实施）。从冻结工程直接生成影片或透明连续帧，统一取景、循环采样、高清渲染和编码验收。[设计与验收](animation-render-export.md)
- **Spine 导出兼容性预检**（待实施）。向 Editor 和 Python 暴露同源结构化诊断，定位网格和动作的导出阻塞。[设计与验收](spine-export-preflight.md)

历史设计与实施记录见[计划归档](../archive/plans/)。
