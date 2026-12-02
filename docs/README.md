# Documentation

- [Repository layout](../MONOREPO.md) and [licensing](../LICENSING.md)
- [SDK boundaries](../MONOREPO.md#sdk-and-language-boundaries), [Python SDK](../crates/zipzi-python/README.md)
- [Editor 创作能力向 SDK 共享层迁移方案](plans/editor-sdk-authoring.md)梳理模型编辑、动画和只读诊断的职责，给出分阶段迁移与验收路径。
- [Python SDK 契约拆分方案](archive/plans/python2-contract-extraction.md): 生成器脱离 Core、SDK、Runtime 实现依赖，保留 Rust 契约来源与本地独立生成
- [Python 契约阶段 6 验收](archive/plans/python2-contract-acceptance.md): 依赖隔离、归档安装、集成回归和实际生成／native 循环耗时
- [Python 生成代码与文档拆分实施方案](archive/plans/python-generated-code-readability/README.md): 文档去重、类型归属、领域拆分、schema 引用和分阶段验收
- [Python 生成代码审查与验收](archive/plans/python-generated-code-readability/python-generated-code-readability-review.md)及[后续精简验收](archive/plans/python-generated-code-readability/python-generated-code-slimming.md): 类型、编解码、安装分发、实际体积和性能对照
- [Python generated reference 全领域推广计划](archive/plans/python-reference-rollout.md): 从 Session/Edit 与 meshes 样板推广到全部公开领域，明确说明来源、分批任务、类型引用与验收门禁
- [Motion Track 重构方案](plans/unified-motion-tracks.md)涵盖类型化轨道、曲线求值、绘制顺序目标及原生项目迁移。
- [Spine 单 Mesh Slot 合并方案](plans/spine-single-mesh-slot-merge.md)列出合并条件、动态排序迁移、加权 Mesh 的树归属与逐帧验收方法。
- Spine 导出草案定义首版可交付的模型、Cubism 依赖诊断和官方运行时对照样例。[Spine 导出设计](plans/spine-export.md)
- [Cubism 和 Spine 大样本导入导出测试](plans/transfer-corpus-validation.md)记录固定样本、官方运行时对照和多轮漂移门槛。
- 建模时可用键盘调整 Mesh、Slot 和绘制组的优先级。[绘制顺序快捷键方案](archive/plans/import-draw-order-and-shortcuts.md)
- [Editor development](../crates/zipzi-editor/README.md) and [dependencies](../vendor/README.md#dependencies)
- [Zipzi 原生骨骼动画与 Spine 数据导入方案](plans/native-skeletal-animation.md)记录实施前的求值设计、首版编辑范围与样本验收标准。
- [Modeling 骨骼与 Warp 融合方案](plans/modeling-rig-warp.md)描述目标工作流、文档关系、求值顺序、兼容范围与分阶段验收。
- [骨骼树中的 Mesh 创建与 Slot 关联方案](plans/mesh-tree-authoring.md)评估按目标创建 Mesh、三棵树的显示规则和 SDK 的分阶段改造范围。
- [Part Tree 与 Deformer Tree 的骨骼拖放方案](plans/rig-tree-drag.md)梳理 Bone、Slot、Mesh 的同级排序、换父级和加入槽的规则，以及手工顺序的持久化方式。
- [Editor 画布建骨与动作编辑方案](plans/editor-canvas-rig-authoring.md)覆盖 Modeling 画骨链、Animation 拖骨与顶点打键，以及两个视口共用手柄的交付顺序。
- SDK Observe 方案覆盖骨骼姿态与蒙皮、像素归属与遮挡、部件隔离与取景、变形来源追踪、参考图对比及区间补采样。[SDK Observe 观察与诊断方案](plans/observe-diagnostics.md)
- [Zipzi 统一原生创作模型重构方案](plans/unified-native-document.md)定义骨骼对象、动作轨道与几何绑定的所有权，以及从 v22 起的迁移与验收路径。
- [Test domains and CI](../tools/README.md#test-coverage)
- [Source, wheel and app artifacts](../tools/README.md#local-distribution-artifacts)
- [Versioning, Alpha releases and package publication preparation](RELEASING.md)
- [Tool guide](../tools/README.md) and [model inventory](../models/README.md)
- [Runtime evidence](archive/plans/runtime/README.md) and [Runtime plan](archive/plans/sdk-runtime-implementation-plan.md), [R2 Editor migration](archive/plans/sdk-runtime/r2-editor.md)
- [zipzi-python construction plan](archive/plans/python-sdk-rewrite-plan.md): independent package, typed API, shared Runtime execution and bounded generation
- [Python P7 closeout](archive/plans/python-sdk-rewrite/p7.md): current macOS/CPython 3.14 scope complete; capability/contract evidence, generated/manual responsibilities, costs, agent results and final artifact identity
- [zipzi-python P3A refactor](archive/plans/python-sdk-rewrite/p3a-api-agent-contract.md): final API, generation boundaries, agent documentation and acceptance gates
- [Runtime R5 / Python P5 animation authoring](archive/plans/sdk-runtime/python2-r5-authoring.md): typed edits, records, SDK plans and addresses; Preview, spatial/GPU observation, fair scheduling and Editor playback isolation are delivered; [R7 acceptance](archive/plans/sdk-runtime/python2-r7-closeout.md) records final workflows, distribution and performance
- [Editor application](../crates/zipzi-editor/README.md), [editing core](../crates/zipzi-editor-core/README.md) and [render adapter](../crates/zipzi-editor-render/README.md)
- [Editor Glue 工具实施方案](archive/plans/editor-glue-tool.md): 连接点／权重连续编辑、原子补点绑定及接缝属性；核心、macOS UI 与原生 Metal 截图已验收
- [动画曲线配置与帧步进方案](archive/plans/animation-curve-authoring.md): 已实现时间线配置入口、五种插值、Bezier 缓动预设、区间级 Frame Step、持久化与 motion3／CAN3 导出验收
- [时间轴区间循环预览与局部时间伸缩实施方案](archive/plans/timeline-range-loop-and-retiming.md)记录初始设计、实际交付的标尺操作、多轨伸缩算法和验收场景。
- [`.zipzi` 原生工程格式设计](plans/native-project-format.md): 单文件容器、原子保存、资源工作集、SDK 生命周期与跨平台文件打开；设计提案，尚未实现
- [Authoring 新内核重写方案](archive/plans/authoring-architecture.md)涵盖所有权、任务协议、API 与旧实现删除清单。[各阶段实施记录](archive/plans/authoring-architecture.md#实施记录)包含验证范围和提交，[阶段 6 对照实验](archive/plans/authoring-architecture/phase-6.md)记录优化基线。
- [Warp Deformer 交互与属性面板方案](archive/plans/warp-deformer-interaction.md): 画布变换、Warp／Rotation 属性透出、Bezier 整形、子对象保形编辑与原始形状恢复
- [Cubism 笔刷交互与需求方案](plans/cubism-brush-interaction.md): Mesh 与 Warp 的四种笔刷、Cubism 操作对齐、Zipzi 面板、待确认交互与验收草案；需求讨论稿，尚未实施
- [Editor 专用工具光标方案](plans/editor-tool-cursors.md): 操作清单、首批范围、macOS 与 Windows 原生实现、状态解析及双平台验收；设计方案，尚未实施
- [对象删除与依赖清理方案](archive/plans/object-deletion.md): 按关系清理引用、统一删除范围、跨域原子计划与影响审阅
- [观察纹理策略实施方案](archive/plans/observation-texture-policy.md): 显式原图与预算缩图、共同尺寸规划、资源预估、批级报告和任务预算生命周期
- [Manual Mesh 编辑实施方案](archive/plans/manual-mesh-editing.md): authoring topology, dashed-edge caches, atomic editing and staged mesh generation
- [Mesh Edit 保留绑定与变形依赖实施方案](archive/plans/mesh-edit-preserve-dependencies.md): source-image/UV editing, shape transfer, preserved deformers and bindings, and operation-specific Glue limits
- [Windows 原生开发支持实施方案](archive/plans/windows-development.md): tooling, platform services, Runtime IPC and Python validation first; GPUI/WGPU desktop integration last
- [Windows 原生 D3D11 验证记录](archive/benchmarks/2026-11-10-windows-d3d11.md): 与 wgpu/DX12 的窗口对照、显存、像素一致性和 SDK 捕获
- [Mesh 拖动求值和提交开销](archive/benchmarks/2026-11-10-control-drag-costs.md): keyform 候选校验与松手索引复用的独立对照
- [Windows 视口预览交付实验](archive/benchmarks/2026-11-10-windows-preview-delivery.md): 绘制前取用后台结果与 UI 线程记录方案的对照
- [Editor 密集输入调度架构](archive/plans/dense-input-scheduling.md)及[网格样板实验](archive/benchmarks/2026-11-10-mesh-dense-input.md): 语义归约、帧调度与同步边界，参数/时间轴接入、约束失败契约及改进策略对照
- [密集输入两个方向的深入研究](archive/plans/dense-input-two-directions.md): 候选与 scene 的实际成本边界、9 份历史 trace、严格帧限流的持续等待反例与原生验证顺序
- [Current topic references](references/README.md) and [benchmark guides](../tools/benchmarks/README.md)
- [Tooling tests](../tools/tests/README.md) and [shared fixtures](../fixtures/README.md)

`plans/` holds active design proposals and implementation plans.
`references/` holds current topic guides. [archive/](archive/README.md) retains completed plans and
historical commands, measurements and paths.
Historical records may describe pre-merge layouts; do not run old commands verbatim.
Current tool paths are listed by function in [tools/README.md](../tools/README.md#directory-ownership).
Current commands run from the repository root unless a guide explicitly says otherwise.
