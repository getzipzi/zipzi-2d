# 计划归档

[当前计划索引](../../plans/README.md)

## 骨骼绑定与 Warp 蒙皮

- [Setup 下编辑已绑定对象的基础形状](setup-baseform.md)。对照 [mao_pro 复测结果](setup-baseform.md#实施结果)与[修复前的工程复现](setup-baseform.md#工程复现)。
- [移除 Bone 的独立 X/Y 镜像](remove-bone-reflection.md)。删除镜像通道，保留有符号缩放。拒绝启用镜像的 Live2D Rotation，列明[原生工程的兼容范围](remove-bone-reflection.md#原生工程)。
- **[统一为 Bone，移除 Rotation Deformer](bone-unification.md)**。Live2D 旋转支点导入为零长度 Bone，Bone 和 Warp 支持属性级联合采样。[能力边界](bone-unification.md#受限嵌套) · [复验记录](bone-unification-verification.md) · [导入调研](live2d-rotation-bones.md)
- **[跟随骨骼与骨骼蒙皮](bone-binding-interaction.md)**。已实现[绑定入口](bone-binding-interaction.md#第一阶段实际入口)、[权重与解除](bone-binding-interaction.md#第二阶段实际入口)和[首次蒙皮预览](bone-binding-interaction.md#第三阶段首版预览)。文中另有尚未接入的交互目标。
- **[Warp 与骨骼蒙皮的组合建模](warp-skinning.md)**。六阶段实现与验证记录包括 [Mesh 蒙皮](post-skin-warp-review.md)、[晶格蒙皮](skinned-warp-review.md)、[大肥鱼双链与单链](fish-rig-regression.md)、[组合样例](warp-skinning-examples.md#组合样例实测)和[表面锚定](surface-anchor-review.md)。[分组样例](warp-skinning-examples.md#逐项交付)仍待美术审阅。

## 求值与播放

- **[zipzi-rust 求值与播放运行时](zipzi-rust-playback.md)**。R0 至 R4 已实施，R5 已评估。[验收记录与性能数据](zipzi-rust-playback-validation.md) · [跨引擎回放](../../../fixtures/playback/replay.json)
- **[统一播放执行器](unified-playback-executor.md)**。第 0 至 8 批完成。[最终调用链](unified-playback-executor.md#最终调用链) · [复验记录](unified-playback-executor.md#复验记录) · [迁移顺序](unified-playback-executor.md#迁移顺序) · [验收与回退](unified-playback-executor.md#验收与回退)
- **[Editor、SDK 与游戏共享的高性能播放内核](shared-playback-kernel.md)**。已实施，[逐项验收](shared-playback-kernel/acceptance.md)记录平台与样本范围。[架构](shared-playback-kernel/architecture.md) · [模型包](shared-playback-kernel/model-package.md) · [阶段 0 至 4](shared-playback-kernel/migration.md) · [阶段 5 至 8](shared-playback-kernel/integration.md) · [功能验收](shared-playback-kernel/parity.md) · [性能验收](shared-playback-kernel/performance.md) · [测试入口](shared-playback-kernel/verification.md)

## Function 与编辑工作台

- **[编辑器快捷键与骨骼 Transform](editor-shortcuts.md)**。记录预设切换、骨骼变换、配权与打键设计。[试用配置](editor-shortcuts.md#可以立即试用的部分) · [现行快捷键清单](../../references/editor-shortcuts.md)
Function v1–v4 是同一未发布分支的开发阶段，共用[原生工程 v53](function-v4.md#格式与回退)。历史构建的临时格式不作为升级来源。

- **[统一数值曲线的编辑与求值](unified-numeric-curves.md)**。参数和骨骼共用原生 Bézier。[数据模型](unified-numeric-curves.md#数据模型) · [落地与复验](unified-numeric-curves.md#落地与复验) · [复审性能记录](unified-numeric-curves-benchmarks.md)
- **[Motion 轨道存储与编辑重构](motion-track-authoring.md)**。统一轨道集合、采样规则和批量编辑。[实际落地](motion-track-authoring.md#实际落地) · [文件兼容与样例](motion-track-authoring.md#文件兼容与样例) · [重构前后对比](motion-track-authoring.md#重构前后对比)
- **[Controller 重构方案 · 参数面板与交互预览](parameter-input-refactor.md)**。滑块、二维盘和整屏交互预览共用[控制器与绑定接口](parameter-input-refactor.md#1-controller-和-binding-接口)。[验证结果](parameter-input-refactor.md#6-重构后验证)
- **[Assets Panel 管理工程资产与引用](assets-panel.md)**。首版已合入，仍待验收。[样例对照](assets-panel.md#代码和样例核对) · [交付顺序与验收](assets-panel.md#交付顺序与验收)
- **[Parameter 名称、关键点与相关参数过滤](parameter-key-markers.md)**。已实现关联查询、过滤和图例。[属性覆盖表](parameter-key-markers.md#属性覆盖表) · [实施结果及剩余目标](parameter-key-markers.md#实施结果)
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

## 已暂停或撤回

- [Viewport Controller](viewport-controllers.md)原型已撤回，保留交互记录。
- [骨骼 AutoSmooth](bone-auto-smooth.md)已停止推进，保留原始设计。
