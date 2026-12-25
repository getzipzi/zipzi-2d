# 计划归档

[当前计划索引](../../plans/README.md)

## Function 与编辑工作台

Function v1–v4 是同一未发布分支的开发阶段，共用[原生工程 v53](function-v4.md#格式与回退)。历史构建的临时格式不作为升级来源。

- **[Function v5](function-v5.md)**（5.0–5.6）。记录函数封装、属性驱动、表情和骨架求解中的函数调用。
- **[拆分 MeshGrid，统一 Parameter 与 Motion 的属性系统](function-property-system.md)**（v53，[实施记录与播放基线复核](function-property-system.md#实施记录)）。用可独立编辑的输出列共享采样布局，两页共用对象属性地址和能力查询。[示例](function-property-system.md#用同一个-mesh-验收) · [实施顺序](function-property-system.md#实施顺序) · [验收与测试](function-property-system.md#验收与测试)
- **Parameter 与 Motion 的属性行和独立打键**（阶段 0–5 已实施）。记录两页的属性支持、独立打键和整组形态编辑。后续数据结构和属性目录重构见上项。[实施记录](editor-parameter-keyforms.md#实施记录) · [计划代号清理与 v53 兼容边界](editor-parameter-keyforms.md#命名与工程版本) · [实施方案与验收](editor-parameter-keyforms.md#实施顺序) · [待办：显示经 Function 驱动的属性](editor-parameter-keyforms.md#待办在参数面板显示经-function-驱动的属性)
- **帧动画与 Function 属性驱动**（P0–P2 已实现，P3 待评审）。先补齐序列帧创作，再让参数直接控制换帧和 Slot 选择，最后支持不依赖 Slot 的普通 Mesh。[求值规则、交付顺序与验收](function-frame-animation.md)
- **Python SDK 动画创作与随包文档**（API v1 已实现）。规定模型发现、Function 接线、动作复用、按键 ID 修改和同源预览，区分 Python 基础接口与 Runtime 选择、追踪能力。[调用示例、实测与验收](python-sdk-animation-authoring.md)
- **Function Grid 统一**（已实施）。七类 Grid 共用容器、寻址、结构编辑和 v53 表结构，保留各自的采样精度与载荷规则。[方案与验收](function-grid.md)
- **[Function v4](function-v4.md)**（[4.0–4.6 首批能力已实现](function-v4.md#实施记录)）。从 Joy 小猫的笑容入手，让一次函数调用驱动多个属性。分批开放数值运算、共享采样、约束输入、自动驱动和连接编辑。[实施顺序](function-v4.md#实施顺序) · [验收](function-v4.md#验收)
- **[Zipzi 编辑工作台](function-editor-ui.md)**（[已实施并完成原生验收](function-editor-ui.md#原生验收记录)）。基于 Function v3.1，支持嵌套动作编辑、参数形态、表情条目、来源追踪和局部连接视图。
- **[Function v3.1](function-v3.1.md)**（[审查与实测](function-v3.1.md#审查与实测)）。修正间接依赖的会话判断，统一采样与接线检查。普通播放复用角色联动工作区，保留详细来源查询。
- **[Function v3](function-v3.md)**（已实现）。表情、角色物理、Pose、交互驱动和骨骼约束接入 Function。可从结果追踪并编辑来源，复用物理配置或单独修改一组。[试用双束工程与往返验证](../../../fixtures/function/playback/README.md)。
- **[Function v2.6](function-v2.6.md)**（[统一编辑入口](function-v2.6.md#启动和回退)）。各布局共用视口和 Function Editor。按文档保留函数标签、编辑目标与预览状态，结果预览只读。
- **[Function v2.5](function-v2.5.md)**（已实现）。参数联动与 Slider 共用 Call，支持有序混合、动态权重和约束串联。[试用 Joy 小猫](../../../fixtures/function/controls/README.md)。
- **[Function v2](function-v2.md)**（已实现）。让函数调用其他函数，在同一条 Timeline 编辑调用节奏、子函数和多维参数形态。以眨眼、转脸和 Spine Slider 为验收场景。
- **[Function v1](function-v1.md)**（已实现）。角色输入、形态和动作共用 Function 数据模型。记录 v53 工程升级、跨动作共享曲线、独立复制和回退演练。

## 对象剪贴板

- **编辑器对象复制与粘贴**（已实现）。说明单选与多选的复制范围、对象间的引用、粘贴位置和撤销行为。[对象复制与粘贴方案](editor-object-clipboard.md)

## Spine

- **Spine Slider、Parameter 与 Timeline 统一编辑**（曾在独立分支实施，后撤出主线）。[交互、实施方案与验证记录](spine-slider-constraint.md)
- **Spine 骨骼继承模式关键帧**（首期在独立分支实施，后撤出主线）。[设计与验收](spine-bone-inherit-timeline.md)
