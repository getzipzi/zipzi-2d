# 计划归档

[当前计划索引](../../plans/README.md)

## Function 与编辑工作台

Function v1–v4 是同一未发布分支的开发阶段，共用[原生工程 v53](function-v4.md#格式与回退)。历史构建的临时格式不作为升级来源。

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
