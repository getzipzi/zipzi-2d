# 计划索引

## 待评审与调研

- [编辑器快捷键与骨骼 Transform](editor-shortcuts.md)（已接入预设切换、骨骼变换、父骨与 IK）。对照 [现有快捷键](../references/editor-shortcuts.md)，设计 Spine 与 Live2D 的变换、配权及打键操作，附[当前版试用配置](editor-shortcuts.md#可以立即试用的部分)。
- [用 Unicode 字符作为 Bone 控制器图标](bone-unicode-icons.md)（待评审）。在画布、层级树与 SDK 观察图复用单色字形轮廓，保留现有内置图标。[工程与接口](bone-unicode-icons.md#工程与接口) · [实施顺序与验收](bone-unicode-icons.md#实施顺序与验收)
- [在父 Motion 中局部修正子函数输出的参数](motion-parameter-corrections.md)（实验完成，尚未实施）。[工程实测](motion-parameter-corrections.md#工程实测) · [实现顺序与验收](motion-parameter-corrections.md#实现顺序与验收)
- [编辑器跨文档对象复制与粘贴](editor-cross-document-clipboard.md)（待评审，暂不实施）。记录依赖匹配、内存预算和粘贴范围。
- [Spine 附件、动画与资源的导入保真度](spine-attachment-import.md)记录 2026-11-26 的导入与重开对照，处理范围待定。
- [混合模型烘焙导出到 Spine 和 MOC3](mixed-model-export-baking.md)（待验证）。区分预制动作与实时控制，列出[优先验证的样例](mixed-model-export-baking.md#优先验证的样例)。
- [Spine 裁剪与 Cubism 蒙版](spine-cubism-clipping.md)（渲染方案评估）。比较裁剪语义和复用 GPU 蒙版的验证要求。

## 已实施计划的后续工作

- [移除 Bone 的独立 X/Y 镜像](remove-bone-reflection.md)（已实施）。删除镜像通道，保留有符号缩放。拒绝启用镜像的 Live2D Rotation，列明[原生工程的兼容范围](remove-bone-reflection.md#原生工程)。

- [Bone 统一](../archive/plans/bone-unification.md)已完成。[复验记录](../archive/plans/bone-unification-verification.md)列出对照结果和未测范围。零长度骨沿用现有交互。
- [绑定交互](../archive/plans/bone-binding-interaction.md#第一阶段实际入口)保留悬停范围描边和页签恢复等目标。[Warp 蒙皮样例](../archive/plans/warp-skinning-examples.md#逐项交付)与[表面锚定](../archive/plans/surface-anchor-review.md)仍待美术审阅。
- [Assets 首版验收](../archive/plans/assets-panel.md#交付顺序与验收)与[参数关键点的剩余目标](../archive/plans/parameter-key-markers.md#实施结果)分别跟踪。函数端口路径见[显示经 Function 驱动的属性](../archive/plans/editor-parameter-keyforms.md#待办在参数面板显示经-function-驱动的属性)。

## 已暂停或撤回

- [Viewport Controller](viewport-controllers.md)原型已撤回，保留交互记录。
- [骨骼 AutoSmooth](bone-auto-smooth.md)已停止推进，保留原始设计。

已实施方案、测试和性能数据见[计划归档](../archive/plans/README.md)。
