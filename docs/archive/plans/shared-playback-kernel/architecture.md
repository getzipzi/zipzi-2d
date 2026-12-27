# 共享内核的职责和依赖

[返回总览](../shared-playback-kernel.md) · [模型包](model-package.md) · [播放语义](playback.md) · [渲染边界](rendering.md)

**每项播放能力只保留一份目标绑定、一份运行时语义校验和一份求值实现。** 核心问题是把已有的准备逻辑迁到共同路径。SDK 从冻结快照直接使用结果，游戏从包加载等价结果。编辑器保留编辑校验、选择和溯源能力。

## 已有实现与重复工作的边界

下表记录调整计划时的分工。迁移后从各入口到共享实现的调用链、保留职责和验证结果见[逐项复验](acceptance.md#调用与行为)。

| 现有路径 | 已经解决的问题 | 下一步 |
| --- | --- | --- |
| Core 的 [PreparedEvaluation](../../../../crates/zipzi-core/src/evaluation/prepared.rs)、[PreparedRig](../../../../crates/zipzi-core/src/skeleton/rig.rs) 和 [FrameEvaluator](../../../../crates/zipzi-core/src/evaluation/evaluator.rs) | 缓存不可变布局、拓扑和选择表，复用工作区，输出带对象身份的完整帧 | 沿用已有准备与失效逻辑。把逐帧所需的索引、数值和求解步骤提取到共享执行层 |
| Animation 的 [SkeletalClip](../../../../crates/zipzi-animation/src/skeletal.rs)、[MotionPreview](../../../../crates/zipzi-animation/src/motion_preview.rs) 和 [MotionEditingPreview](../../../../crates/zipzi-animation/src/motion_editing_preview.rs) | 绑定轨道，处理混合、事件、表情、物理、原始动作编辑和回拖 | 保留宿主操作和观察接口。下移时间、采样、混合、状态步进规则 |
| [zipzi-eval](../../../../crates/zipzi-eval/src/lib.rs) | 两条路径已经共用骨骼变换、IK、Transform、Path 的数学计算、部分曲线及蒙皮运算 | 在这里逐步统一执行数据与算法，保持无工程、文档和会话依赖 |
| [zipzi-rust](../../../../crates/zipzi-rust/README.md) | 原单动作代码已迁至 Eval 的 [CompiledModel](../../../../crates/zipzi-eval/src/model.rs)、[绑定](../../../../crates/zipzi-eval/src/model/prepare.rs)、[实例](../../../../crates/zipzi-eval/src/model/instance.rs) 和 [输出](../../../../crates/zipzi-eval/src/model/output.rs) | 保持游戏入口独立，在 Core、Animation 与 Eval 之间消除剩余重复逻辑 |

`Model::player()` 通过 `authoring` 调用完整预览。[SDK 示例](../../../../crates/zipzi-rust/examples/sdk_playback.rs) 从冻结快照直接取得 `CompiledModel`。独立游戏从整模包取得同类型计划。`instance()` 提供局部采样和单动作时钟，`timeline()` 管理激活、混合、回拖与事件。

## 共享执行与按需观察

以下是迁移后的目标。完整帧和紧凑帧保留不同的存储和生命周期。同一输入的激活、混合、约束顺序、变形和事件由 Eval 决定。完整预览可以在对应步骤采集来源、约束轨迹、隐藏几何与拾取数据。紧凑播放只保留渲染所需的依赖及宿主请求的结果。切换观察需求不能再次积分、派发事件或改变可见几何。

同一冻结来源的 Core 和 Animation 应能直接使用已准备的静态块和动作绑定。编辑筛选、候选值和手动覆盖作为输入传递。独立游戏进程从逻辑记录重新准备等价布局，按稳定 ID 对照。跨进程不比较内存地址或要求索引顺序相同。

## 数据流

```text
DocumentState + 资源版本 → Core 提取模型表 + Animation 提取动作及调度描述
                                      ↓
                                  ModelInput ───────→ 离线编码 → model.zzr
                                      ↓                            ↓
SDK / Editor 直接准备 ─────────→ Eval.prepare ←── ModelInput ←── 游戏预检与解码
                                      ↓
                          CompiledModel + Instance / Timeline
                                      ↓
                           Eval 执行 + 独占 Workspace
                           ├─ RenderFrameView → 宿主或 Render
                           ├─ 骨骼、控制结果与事件 → 宿主
                           └─ 按需捕获 → Core 完整帧、SDK 观察与编辑器追踪
```

图中箭头表示数据流。Cargo 依赖按下表约束。沿用现有 crate，首轮不增加独立编译器或工程格式。

| 层 | 拥有的逻辑 | 依赖约束 |
| --- | --- | --- |
| Core | 从 [EvaluationModel](../../../../crates/zipzi-core/src/evaluation/model.rs) 提取源表，检查编辑合法性，维护版本、来源和共享块 | 只向下依赖 Eval 与公共类型。不接触动作调度或包格式 |
| Animation | 提取动作、登记和调用语义，组织预览操作、历史与检查点。组合 Core 提供的表和动作输入 | 依赖 Core 和 Eval。SDK 和离线导出器调用同一个整模输入构造函数 |
| Eval | 定义 `ModelInput`，集中校验、绑定、编排与逐帧执行 | 只使用通用值和数值算法。禁止依赖文档、包编解码、会话、Render 或设备 |
| zipzi-rust | 游戏 API、文件记录、加载和宿主资源映射 | 默认构建依赖 Eval、公共类型和派生宏。工具通过 `authoring` 使用 Core、Animation 和 Project，`sdk` 特性只用于适配。SDK 不反向依赖游戏库 |
| SDK 与 Editor | 选择快照、资源租约、缓存和展示策略 | SDK 走内存路径。托管会话、任务和事件继续由 [zipzi-runtime](../../../../crates/zipzi-runtime/README.md) 管理 |
| Render | 从帧视图生成场景与颜色计划，向具体后端提供执行计划 | Render 消费下层接口。默认游戏构建无需 Render、Core 或具体后端 |

## 旧结构如何退出

下表第一列沿用 `7229bacec` 的名称，便于核对迁移前的实现。游戏端的单动作结构已经删除。当前要合并的是 Core、Animation 与 Eval 之间的重复执行逻辑，具体入口见[阶段 2](migration.md#阶段-2-迁移骨架准备与变形)。

| 起点 | 迁入 Eval 的部分 | 留在原层的部分 | 验收阶段 |
| --- | --- | --- | --- |
| [PreparedEvaluation](../../../../crates/zipzi-core/src/evaluation/prepared.rs) | 拓扑、网格布局、选择表和绘制依赖 | 持有共享布局与编辑器信息，复用未失效块 | 2、6、7 |
| [PreparedRig](../../../../crates/zipzi-core/src/skeleton/rig.rs) 与 Rust `Rig` | 同一骨骼、槽、皮肤、求解和蒙皮计划 | Core 暴露观察与编辑查询，游戏直接使用 Eval 的求解器 | 2、3、5 |
| [SkeletalClip](../../../../crates/zipzi-animation/src/skeletal.rs) 与 Rust `Tracks` | `MotionPlan` 的目标绑定、曲线、稀疏区间、时间和采样 | Animation 管理操作、预览策略及来源，移除独立目标表 | 1、2、5 |
| `FrameEvaluator` 与 Rust `Geometry` | 按请求计算姿态、几何、裁剪与合成输入 | Core 按需补齐完整帧和追踪，游戏借用紧凑输出 | 3、6、7 |
| `RigClip`、`RigPlayer` | 模型、动作目录、实例和工作区 | 游戏 API、工具与调用方已切换，后续复验整模交付 | 4 |

Core 可以独立准备模型的静态部分。Eval 提供分块准备入口，整体 `prepare` 按依赖调用这些步骤。Animation 复用已准备的静态块，只补充动作和调用绑定。游戏解码后从空缓存调用相同步骤。SDK 缓存命中时禁止再建整套槽位表。用计数器检查每个新布局只准备一次，清空缓存后结果与复用时相同。

## 内部分工

建议在 `zipzi-eval` 内按职责组织模块，现有算法随调用方迁移。

| 模块 | 负责内容 |
| --- | --- |
| `model`、`prepare` | 逻辑表、依赖图、校验、索引和内存预算 |
| `animation`、`function`、`physics` | 时钟、输入调度、事件、曲线、混合、函数调用和步进 |
| `rig`、`deformation` | 约束、蒙皮、稀疏变形、参数网格、Warp 与 Glue |
| `scene`、`output` | 可见性、隐藏依赖、裁剪关系、借用帧及可选观察结果 |
| `instance` | 实例状态、工作区容量、检查点和恢复 |

## 共享数据和每帧工作量

| 建议结构 | 生命周期 | 主要内容 |
| --- | --- | --- |
| `CompiledModel` | 同一模型版本的角色共享 | 骨骼树、约束顺序、槽和皮肤索引、网格拓扑、绑定点、材质、资源表、函数及场景依赖、动作目录和所有 `MotionPlan` |
| `MotionPlan` | 模型内每条动作一份 | 曲线、稀疏偏移、通道写入目标、离散键、循环周期和事件。登记的淡化设置与动作本体分离 |
| `Instance` | 每个角色独有 | 播放队列、局部时钟、循环序号、输入、皮肤组合、事件游标、物理和调用状态 |
| `Workspace` | 每实例或独占任务复用 | 局部姿态、世界矩阵、写入标记、路径和变形临时区、可见项、顶点与命令。借用帧释放后才能复用相应存储 |
| 来源映射与观察结果 | SDK、Editor 按请求持有 | 稳定 ID 与稠密索引的对应、隐藏几何、约束轨迹、贡献来源和诊断。游戏只保留公开查找所需的映射 |

编译时解析 ID、确定父子顺序、绑定通道和依赖。对每个可选阶段记录实际读写集合。只有所有影响附件、路径和绘制顺序的输入都能由离散键确定时，才提前生成布局。皮肤、混合或 Function 能改变结果时，编译候选表，运行时只重算受影响的选择。避免枚举皮肤与动作的笛卡尔积。沿用现有离散布局规模保护，并分别限制编译内存与加载后展开的总量。

推进时间、求姿态、产生几何、捕获诊断分开请求。按输出反向收集依赖，隐藏的路径、遮罩源、Glue 端点、物理驱动和离屏输入仍可参与计算。无状态角色可只推进时钟，带历史的角色保留必要子步和事件。相同状态的再次读取复用结果，不能重复积分或触发事件。完整帧和紧凑帧共享计算，避免先创建全量 `DrawableFrame` 再过滤。

**维护规则。** 以新增约束通道为例，Core 和 Animation 负责从工程中取得目标、默认值和键。文件记录只增加无法由已有数据推导的字段。Eval 统一实现目标校验、写入位置分配、插值和求解，SDK 与游戏都调用该实现。若只是把每帧查表改成编译时绑定，变更应止于 Eval 的准备和执行代码，导出器、读取器及固定样本保持原样。

每次迁移都记录旧实现的位置和删除提交。若仅新增一个通道就需要分别在 Core 与游戏端实现目标查找、默认值、插值或求解，将其视为架构验收失败。
