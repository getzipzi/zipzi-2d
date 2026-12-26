# 计划索引

- **[跟随骨骼与骨骼蒙皮](bone-binding-interaction.md)**（[绑定入口](bone-binding-interaction.md#第一阶段实际入口) · [权重与解除](bone-binding-interaction.md#第二阶段实际入口) · [权重预览](bone-binding-interaction.md#第三阶段首版预览)）。选中网格或弯曲变形器决定影响范围，骨骼绑定工具提供两种动作。涵盖选骨、父级变化、权重编辑、解除和动画工作区。
- **[统一数值曲线的编辑与求值](unified-numeric-curves.md)**（[已实施](unified-numeric-curves.md#落地与复验)）。移除轨道级 `Standard / Spine` 分类，让参数和骨骼共用原生 Bézier。首键前行为、区间插值和目标应用各自独立。[数据模型](unified-numeric-curves.md#数据模型) · [格式边界](unified-numeric-curves.md#格式边界) · [实施顺序与验收](unified-numeric-curves.md#实施顺序与验收)
- **[Motion 轨道存储与编辑重构](motion-track-authoring.md)**（已实施）。在未发布的 v53 内统一数值曲线存储、轨道集合和批量编辑，保留各类曲线的采样规则。[存储设计](motion-track-authoring.md#数据模型) · [文件兼容与样例](motion-track-authoring.md#文件兼容与样例) · [重构前后对比](motion-track-authoring.md#重构前后对比)
- **[Warp 与骨骼蒙皮的组合建模](warp-skinning.md)**（第一阶段已有[实现与实测](post-skin-warp-review.md)，第二阶段已有[晶格蒙皮实测与复现步骤](skinned-warp-review.md)，第三阶段使用[大肥鱼双链基准](fish-rig-regression.md)）。让蒙皮 Mesh 保留父变形器，也能直接给 Warp 晶格配权。用同一组头发对照转头、惯性、图层同步与发梢控制。[逐项审阅样例与交付要求](warp-skinning-examples.md)
- **[Controller 重构方案 · 参数面板与交互预览](parameter-input-refactor.md)**（通用接口已实现）。[Controller 和 Binding 接口](parameter-input-refactor.md#1-controller-和-binding-接口)统一参数映射和批量目标，收拢滑块与数字拖动的 Motion 编辑流程，保留交互预览的时钟和释放行为。[合入顺序](parameter-input-refactor.md#4-重构顺序与验收) · [验证结果](parameter-input-refactor.md#6-重构后验证)
- [Viewport Controller 原型记录](viewport-controllers.md)（已搁置，代码已移除）。
- **[zipzi-rust 求值与播放运行时](../plan/zipzi-rust-playback.md)**（已实施）。[验收和性能数据](../plan/zipzi-rust-playback-validation.md) · [跨引擎回放](../../fixtures/playback/replay.json)。覆盖模型查询、播放生命周期、混合控制、命中区与挂点。
- **[统一播放执行器](unified-playback-executor.md)**（已完成）。[最终调用链](unified-playback-executor.md#最终调用链) · [复验记录](unified-playback-executor.md#复验记录)。将完整预览、SDK 与游戏的播放步进、动作调度、历史和事件交付统一到 Eval，按需提供编辑观察数据。[迁移顺序](unified-playback-executor.md#迁移顺序) · [验收与回退](unified-playback-executor.md#验收与回退)
- **[Editor、SDK 与游戏共享的高性能播放内核](shared-playback-kernel.md)**（已完成，平台范围见验收记录）。[逐项验收](shared-playback-kernel/acceptance.md) · [架构](shared-playback-kernel/architecture.md) · [模型包](shared-playback-kernel/model-package.md) · [阶段 0 至 4](shared-playback-kernel/migration.md) · [阶段 5 至 8](shared-playback-kernel/integration.md) · [功能验收](shared-playback-kernel/parity.md) · [性能验收](shared-playback-kernel/performance.md)
- **[Assets Panel 管理工程资产与引用](assets-panel.md)**（已实现，待验收）。统一动作、表情、函数、参数物理和姿势的管理入口。参数与约束保留独立面板。迁入原有列表操作后移除三个旧面板和 Function Editor 常驻「打开」。[样例对照](assets-panel.md#代码和样例核对) · [交付顺序与验收](assets-panel.md#交付顺序与验收)
- **[在父 Motion 中局部修正子函数输出的参数](motion-parameter-corrections.md)**（已验证求值，待评审）。保留共享子动作，在父级时间轴上为一次调用增加局部修正。[工程实测](motion-parameter-corrections.md#工程实测) · [实现顺序与验收](motion-parameter-corrections.md#实现顺序与验收)
- **[Parameter 名称、关键点与相关参数过滤](parameter-key-markers.md)**（关联查询与图例已实施）。三处共用同一份选区关联结果。各类键统一用菱形，当前值沿用原来的圆形滑块。[约束示例](parameter-key-markers.md#名称关键点和过滤器用同一条规则) · [属性覆盖表](parameter-key-markers.md#属性覆盖表)
- **编辑器跨文档对象复制与粘贴**（待评审，暂不实施）。讨论同一编辑器内的复制范围、依赖匹配和内存管理。当前保留单文档实现。[跨文档复制方案](editor-cross-document-clipboard.md)
- **骨骼 AutoSmooth**（已停止推进）。保留自动切线、编辑规则和格式兼容性的原设计。[设计记录](bone-auto-smooth.md)
- **Spine 附件、动画与资源的导入保真度**。记录 2026-11-26 的导入与保存重开对照，涵盖链接网格、物理轨道、事件音频和图集采样。[导入样例与差异](spine-attachment-import.md)
- **[混合模型烘焙导出到 Spine 和 MOC3](mixed-model-export-baking.md)**（缺口记录，待验证）。区分预制动作回放与实时参数控制，列出两个导出方向的阻断条件、候选转换和[优先验证的样例](mixed-model-export-baking.md#优先验证的样例)。
- **Spine 裁剪与 Cubism 蒙版**（渲染方案评估）。说明两种格式如何确定裁剪范围，以及 Spine 复用 GPU 蒙版前需要对照的像素结果、耗时和纹理内存。[裁剪语义与验证项](spine-cubism-clipping.md)

函数端口的完整路径展示见[参数面板显示经 Function 驱动的属性](../archive/plans/editor-parameter-keyforms.md#待办在参数面板显示经-function-驱动的属性)。

历史设计与实施记录见[计划归档](../archive/plans/README.md)。
