# 计划索引

- **[拆分 MeshGrid，统一 Parameter 与 Motion 的属性系统](function-property-system.md)**（v53，[实施记录与两项基线差异](function-property-system.md#实施记录)）。用可独立编辑的输出列共享采样布局，两页共用对象属性地址和能力查询。[示例](function-property-system.md#用同一个-mesh-验收) · [实施顺序](function-property-system.md#实施顺序) · [验收与测试](function-property-system.md#验收与测试)
- **Parameter 与 Motion 的属性行和独立打键**（阶段 0–5 已实施）。记录两页的属性支持、独立打键和整组形态编辑。后续数据结构和属性目录重构见上项。[实施记录](editor-parameter-keyforms.md#实施记录) · [计划代号清理与 v53 兼容边界](editor-parameter-keyforms.md#命名与工程版本) · [实施方案与验收](editor-parameter-keyforms.md#实施顺序) · [待办：显示经 Function 驱动的属性](editor-parameter-keyforms.md#待办在参数面板显示经-function-驱动的属性)
- **帧动画与 Function 属性驱动**（实施中）。先补齐序列帧创作，再让参数直接控制换帧和 Slot 选择，最后支持不依赖 Slot 的普通 Mesh。[求值规则、交付顺序与验收](function-frame-animation.md)
- **Python SDK 动画创作与随包文档**（API v1 已定稿，待实现）。规定模型发现、Function 接线、动作复用、按键 ID 修改和同源预览，区分 Python 基础接口与 Runtime 选择、追踪能力。[调用示例、实测与验收](python-sdk-animation-authoring.md)
- **Function Grid 统一**（已实施）。七类 Grid 共用容器、寻址、结构编辑和 v53 表结构，保留各自的采样精度与载荷规则。[方案与验收](function-grid.md)
- **编辑器跨文档对象复制与粘贴**（待评审，暂不实施）。讨论同一编辑器内的复制范围、依赖匹配和内存管理。当前保留单文档实现。[跨文档复制方案](editor-cross-document-clipboard.md)
- **骨骼 AutoSmooth**（已停止推进）。保留自动切线、编辑规则和格式兼容性的原设计。[设计记录](bone-auto-smooth.md)
- **Spine 附件、动画与资源的导入保真度**。记录 2026-11-26 的导入与保存重开对照，涵盖链接网格、物理轨道、事件音频和图集采样。[导入样例与差异](spine-attachment-import.md)
- **Spine 裁剪与 Cubism 蒙版**（渲染方案评估）。说明两种格式如何确定裁剪范围，以及 Spine 复用 GPU 蒙版前需要对照的像素结果、耗时和纹理内存。[裁剪语义与验证项](spine-cubism-clipping.md)

历史设计与实施记录见[计划归档](../archive/plans/README.md)。
