# 计划索引

- **编辑器对象复制与粘贴**（已实现）。说明单选与多选的复制范围、对象间的引用、粘贴位置和撤销行为。[对象复制与粘贴方案](editor-object-clipboard.md)
- **编辑器跨文档对象复制与粘贴**（待评审，暂不实施）。讨论同一编辑器内的复制范围、依赖匹配和内存管理。当前保留单文档实现。[跨文档复制方案](editor-cross-document-clipboard.md)
- **骨骼 AutoSmooth**（已停止推进）。保留自动切线、编辑规则和格式兼容性的原设计。[设计记录](bone-auto-smooth.md)
- **Spine 附件、动画与资源的导入保真度**。记录 2026-11-26 的导入与保存重开对照，涵盖链接网格、物理轨道、事件音频和图集采样。[导入样例与差异](spine-attachment-import.md)
- **Spine Slider、Parameter 与 Timeline 统一编辑**（待实施）。用 Timeline 编辑多维参数切片，按约束顺序采样动作，并让原生参数驱动 Slider。以二维网格实验和官方 Diamond 对照帧验收。[交互、实施方案与验证记录](spine-slider-constraint.md)
- **Spine 骨骼继承模式关键帧**（待实施）。支持动画中切换骨骼继承模式，覆盖导入、约束求值和原生工程保存重开。[设计与验收](spine-bone-inherit-timeline.md)
- **Spine 裁剪与 Cubism 蒙版**（渲染方案评估）。说明两种格式如何确定裁剪范围，以及 Spine 复用 GPU 蒙版前需要对照的像素结果、耗时和纹理内存。[裁剪语义与验证项](spine-cubism-clipping.md)

历史设计与实施记录见[计划归档](../archive/plans/)。
