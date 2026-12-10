# 计划索引

- **骨骼 AutoSmooth**（待实施）。与普通轨共用自动切线和编辑规则，说明原生工程保存重开、骨骼播放及 Spine 导出的兼容条件。[设计与验收](bone-auto-smooth.md)
- **Spine 附件、动画与资源的导入保真度**。记录 2026-11-26 的导入与保存重开对照，涵盖链接网格、物理轨道、事件音频和图集采样。[导入样例与差异](spine-attachment-import.md)
- **Spine 骨骼继承模式关键帧**（待实施）。支持动画中切换骨骼继承模式，覆盖导入、约束求值和原生工程保存重开。[设计与验收](spine-bone-inherit-timeline.md)
- **Spine 裁剪与 Cubism 蒙版**（渲染方案评估）。说明两种格式如何确定裁剪范围，以及 Spine 复用 GPU 蒙版前需要对照的像素结果、耗时和纹理内存。[裁剪语义与验证项](spine-cubism-clipping.md)
- **Spine 导出兼容性预检与多岛附件**（已实现）。Editor 和 Python 可检查指定版本。导出器按岛生成 Spine 附件，报告剩余的拓扑和动画阻塞。[设计与验收](spine-export-preflight.md)

历史设计与实施记录见[计划归档](../archive/plans/)。
