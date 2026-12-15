# 计划索引

- **[Function v1](function-v1.md)**（待评审）。用 Function 统一表达角色和动作，将参数、形态和动画数据分阶段迁入现有文档，验证工程升级与回退后再切换默认保存格式。
- **编辑器对象复制与粘贴**（已实现）。说明单选与多选的复制范围、对象间的引用、粘贴位置和撤销行为。[对象复制与粘贴方案](editor-object-clipboard.md)
- **编辑器跨文档对象复制与粘贴**（待评审，暂不实施）。讨论同一编辑器内的复制范围、依赖匹配和内存管理。当前保留单文档实现。[跨文档复制方案](editor-cross-document-clipboard.md)
- **骨骼 AutoSmooth**（已停止推进）。保留自动切线、编辑规则和格式兼容性的原设计。[设计记录](bone-auto-smooth.md)
- **Spine 附件、动画与资源的导入保真度**。记录 2026-11-26 的导入与保存重开对照，涵盖链接网格、物理轨道、事件音频和图集采样。[导入样例与差异](spine-attachment-import.md)
- **Spine Slider、Parameter 与 Timeline 统一编辑**（历史方案，已撤出主线）。[交互、实施方案与验证记录](spine-slider-constraint.md)
- **Spine 骨骼继承模式关键帧**（历史方案，已撤出主线）。[设计与验收](spine-bone-inherit-timeline.md)
- **Spine 裁剪与 Cubism 蒙版**（渲染方案评估）。说明两种格式如何确定裁剪范围，以及 Spine 复用 GPU 蒙版前需要对照的像素结果、耗时和纹理内存。[裁剪语义与验证项](spine-cubism-clipping.md)

历史设计与实施记录见[计划归档](../archive/plans/)。
