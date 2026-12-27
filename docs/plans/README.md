# 计划索引

## 当前改造

- **[统一为 Bone，移除 Rotation Deformer](bone-unification.md)**（方案已选定，待实施）。按 Warp 祖先限制蒙皮、IK 和骨骼物理，保留外观、BlendShape、文件兼容与回导。[能力边界](bone-unification.md#受限嵌套) · [实施顺序](bone-unification.md#实施顺序) · [验收](bone-unification.md#验收矩阵)
- [Live2D 导入调研](live2d-rotation-bones.md)记录 13 个 MOC3 文件的层级、两种实验和反例，作为改造前的对照。

## 待评审与调研

- [编辑器快捷键与骨骼 Transform](editor-shortcuts.md)（已接入预设切换、骨骼变换、父骨与 IK）。对照 [现有快捷键](../references/editor-shortcuts.md)，设计 Spine 与 Live2D 的变换、配权及打键操作，附[当前版试用配置](editor-shortcuts.md#可以立即试用的部分)。
- [在父 Motion 中局部修正子函数输出的参数](motion-parameter-corrections.md)（实验完成，尚未实施）。[工程实测](motion-parameter-corrections.md#工程实测) · [实现顺序与验收](motion-parameter-corrections.md#实现顺序与验收)
- [编辑器跨文档对象复制与粘贴](editor-cross-document-clipboard.md)（待评审，暂不实施）。记录依赖匹配、内存预算和粘贴范围。
- [Spine 附件、动画与资源的导入保真度](spine-attachment-import.md)记录 2026-11-26 的导入与重开对照，处理范围待定。
- [混合模型烘焙导出到 Spine 和 MOC3](mixed-model-export-baking.md)（待验证）。区分预制动作与实时控制，列出[优先验证的样例](mixed-model-export-baking.md#优先验证的样例)。
- [Spine 裁剪与 Cubism 蒙版](spine-cubism-clipping.md)（渲染方案评估）。比较裁剪语义和复用 GPU 蒙版的验证要求。

## 已实施计划的后续工作

- [绑定交互](../archive/plans/bone-binding-interaction.md#第一阶段实际入口)保留悬停范围描边和页签恢复等目标。[Warp 蒙皮样例](../archive/plans/warp-skinning-examples.md#逐项交付)与[表面锚定](../archive/plans/surface-anchor-review.md)仍待美术审阅。
- [Assets 首版验收](../archive/plans/assets-panel.md#交付顺序与验收)与[参数关键点的剩余目标](../archive/plans/parameter-key-markers.md#实施结果)分别跟踪。函数端口路径见[显示经 Function 驱动的属性](../archive/plans/editor-parameter-keyforms.md#待办在参数面板显示经-function-驱动的属性)。

## 已暂停或撤回

- [Viewport Controller](viewport-controllers.md)原型已撤回，保留交互记录。
- [骨骼 AutoSmooth](bone-auto-smooth.md)已停止推进，保留原始设计。

已实施方案、测试和性能数据见[计划归档](../archive/plans/README.md)。
