# 骨骼 AutoSmooth 与普通轨道共用曲线编辑逻辑

已停止推进，2026-12-10。审计第 3.5 节以已实现的骨骼 Bézier 显示和手动编辑结项。以下保留原始设计。[GitHub 排查报告 §3.5](github-issues-audit.md)

原设计目标是让动画师将骨骼位移 X/Y、旋转、缩放 X/Y、剪切 X/Y 的选中区间设为自动平滑。移动中间关键帧时，左右曲线和画布姿势随之更新，保存重开后仍可联动。普通参数、模型及 Part 不透明度轨道沿用现有编辑和播放行为。

## 实现边界

普通轨已经把相邻的自动区间组成一组，再由 `compile_motion_auto_smooth` 求 Bézier 手柄。组两端的斜率为零，中间键用按时间间距加权的 PCHIP 切线，遇到平台或折返取零。骨骼分量也能提供同样的时间和值，可直接复用这套规则。骨骼播放器按 Bézier 参数顺序生成九个内部点，再在采样边上按时间插值。手柄相同的两条轨道在帧间可以取到不同的值。[普通轨分组](../../../crates/zipzi-animation/src/motion.rs) · [切线计算](../../../crates/zipzi-eval/src/motion/interpolation.rs#L103) · [骨骼求值](../../../crates/zipzi-animation/src/skeletal.rs) · [已有骨骼 Bézier 设计](bone-bezier-authoring.md)

| 位置 | 要做的改动 |
| --- | --- |
| `zipzi-animation` | 从普通轨编译器提取“按自动标记找连续区间 → 读取端点 → 生成每段两只手柄”的逻辑。输入为有序的 `MotionPoint` 和每段是否自动，结果按区间索引返回。普通轨将结果写入现有 `CompiledSegment`，骨骼轨将结果交给 Spine 标量采样器。 |
| `zipzi-sdk` | 两类轨道共用区间选择、自动组边界、变更前手柄的获取，以及自动与手动之间的切换规则。分别写回 `MotionSegment` 和 `ScalarSegment`。普通轨原有的受限 Bézier、预设标签及 Frame Step 仍由普通轨处理。 |
| Editor 与导出器 | 从同一份轨道内容取得有效控制点，供曲线图、属性面板、画布预览、SDK 采样和 Spine 导出使用。编辑器负责把输入转换成命令，导出器负责把控制点编码到目标格式。 |

## 原生格式与旧工程

建议在骨骼 `ScalarSegment` 增加 `auto_smooth: bool`，缺省为 `false`，写盘时省略默认值。区间仍从前一键开始，以本段的 `key_id` 和 `end` 结束。自动段保存端点和模式，两只手柄由同组关键帧派生。这样一次拖动只需提交关键帧和显式模式的变化，撤销和重开均可从文档重建曲线。[标量区间](../../../crates/zipzi-contract/src/skeleton/animation.rs) · [原生轨道编解码](../../../crates/zipzi-project/src/codec/motion_tracks.rs)

- 当前写盘版本是 **v48**。实施时若下一版本号仍可用，升至 **v49**。自动段仅允许出现在骨骼通道，要求端点时间严格递增、`stepped == false`、`interior` 为空、`spine_bezier` 为空。Core 在装入和提交文档时校验这些约束。Project 在解码时拒绝标有旧版本号却带新模式的文件。同步更新共享契约、二进制编解码和生成的 Python 类型，另测 Local 与 Connected 的查询及写入。[版本常量](../../../crates/zipzi-project/src/codec/mod.rs) · [解码准入](../../../crates/zipzi-project/src/codec/state_decode.rs) · [现有曲线校验](../../../crates/zipzi-core/src/skeleton/animation.rs)
- 已支持的旧工程按原字段解释。线性和阶跃保留原模式，只有 `interior` 的区间保留原采样点及点序。带 `spine_bezier` 的区间保留手动控制点，即使手柄数值恰好等于 PCHIP 解。导入 Spine JSON 或二进制时也按源载荷建轨。首次打开、选中区间及另存时均无需拟合或重算这些区间。
- 兼容测试覆盖已发行的 v22、v23、v24、v47、v48，拒绝未发行的中间版本。使用 v48 验证有序采样和 Spine 手柄两种存储布局。[原生兼容测试](../../../crates/zipzi-project/tests/native_compatibility.rs)

## 编辑行为

现有 `MotionCurveEdit::Interpolation { keys, kind: AutoSmooth }` 和 `QueryMotionIntervals` 足以表达请求。SDK 的准入、查询与面板共用按操作判断的能力规则。现有能力枚举将 AutoSmooth 与反向阶跃放在同一级，实施时应拆开判断，骨骼仅新增 AutoSmooth 准入。显式转换接受端点时间递增的线性、阶跃和时间单调的手动 Bézier 区间，已自动的区间重复设置应为空操作。旧采样折线、零时长和时间回折的手动区间沿用原有播放与编辑规则，本期直接转自动时在查询和写入中给出一致的拒绝原因。骨骼计算使用局部贡献值，面板显示叠加基础姿势后的角度或位移时，应先转换回贡献值。[区间准入](../../../crates/zipzi-sdk/src/motion_curve/intervals.rs) · [曲线命令](../../../crates/zipzi-sdk/src/motion_curve.rs) · [时间轴投影](../../../crates/zipzi-editor-core/src/timeline/projection.rs)

| 操作 | 提议的结果 |
| --- | --- |
| 选择一个或多个区间设为自动 | 每个轨道分量独立分组。相邻自动段连成一组，手动、线性、阶跃和采样段是组边界。单段两端切线均为零。末尾键沿用现有“没有出段”的规则。 |
| 移动键、改值、缩放时间 | 从这次操作的最终键集求一次解。改共享端点时保留现有手动区间的端点编辑规则，自动组的切线按新键重算。普通轨和骨骼轨分别用自己的求值器播放结果。 |
| 在自动区间插键、删键 | 骨骼插键未指定值时，先按原轨道在该时刻的实际播放值取样。普通轨沿用取基础曲线值的行为，Frame Step 的采样保持独立处理。拆出的两段继承自动模式并重算，插键点命中原值，其他时刻允许随新切线变化。删除中间键合段时，若左侧保留键的原出段为自动，新出段继承自动。其余情况沿用各轨道已有合段规则。手动骨骼曲线继续走现有保形插键路径。[普通轨插键](../../../crates/zipzi-sdk/src/motion_curve.rs) · [骨骼插删键](../../../crates/zipzi-sdk/src/motion_curve/skeletal.rs) |
| 转手动 Bézier、拖手柄、套缓动预设 | 批量转手动时先从同一份修改前快照取出所有目标段的有效手柄，再统一写回。拖一只手柄时先固定这一段的两只手柄，再改指定坐标。套预设时使用预设生成的两个手柄。选中段成为手动，相邻自动段按新的组边界重算。 |
| 锁定、取消、撤销 | 修改前检查选中区间及因自动组边界或邻键变化而实际改变手柄的区间。骨骼编辑若影响受锁区间则整批拒绝，未变化的远端区间不阻塞。查询与提交给出相同原因。一个拖动复用既有预览事务，释放形成一条 Undo，取消恢复手势前的模式、键和姿势。[时间轴编辑](../../../crates/zipzi-editor-core/src/timeline/editing.rs) |

## 播放与 Spine 导出

1. 在 `zipzi-animation` 提供骨骼轨道的只读求值视图。遇到自动组时生成有效手柄，手动和采样区间直接借用原载荷。让骨骼动作绑定及其增量更新、编辑预览、按当前姿势插键、图上绘制和导出都使用这个入口。逐一接入直接读取 `spine_bezier` 或调用 `sample_scalar_curve` 的骨骼路径。自动段在原始文档中没有显式手柄，绕过编译会把它误作线性。[动作绑定与采样](../../../crates/zipzi-animation/src/skeletal.rs) · [姿势写键](../../../crates/zipzi-sdk/src/authoring/commands/bone_pose.rs) · [骨轨投影](../../../crates/zipzi-editor-core/src/timeline/projection/skeletal.rs)
2. 用轨道初始点和不可变段数组的身份判断能否复用编译结果。首键单独变化也要触发更新。拖动时使受影响分量的自动组失效，播放和导出复用已编译手柄。普通轨继续使用原有 Bézier 求值。骨骼手柄继续生成 Spine 的九个内部点，旧采样折线则沿用文件中的点数和次序。
3. 骨骼导出沿用当前逐分量时间线。在**起始键**写 Spine 的 `curve: [t1, v1, t2, v2]`，使用与预览相同的两只有效手柄，并保留原始键时间、键值和数量。手动段沿用原控制点，旧采样段沿用已有导出规则和失败诊断。原生重开后仍可自动重算。Spine 再导入得到形状等价的手动 Bézier。沿用项目原有的 4.3.26 / 4.2.43 导出目标选择。[逐分量导出](../../../crates/zipzi-spine/src/export/animation.rs) · [目标版本选择](../../../crates/zipzi-spine/src/export.rs)

## 实施顺序与验收

| 顺序 | 交付与通过条件 |
| --- | --- |
| 1. 抽取共用分组和切线计算 | 先用普通轨现有参考用例锁定行为。对不等距键、平台、折返、手动分隔和单段组，抽取前后的普通轨控制点及采样值一致。用旋转键 `(0 s, 0°) → (0.5 s, 30°) → (1 s, 60°)` 对照两类轨道的有效手柄。与中间键相连的两个手柄应分别取 20°、40°。把中间键改成 80° 后，折返点切线归零，这两个手柄都应取 80°。[数值参考测试](../../../crates/zipzi-animation/tests/motion_authoring.rs) |
| 2. 接入格式和骨骼播放 | 将同一组旧夹具在修改前采样作为基线。对支持版本执行“打开 → 保存为新格式 → 重开”，核对键 ID、手柄、采样点序、端点、九个内部点及采样边中点的播放值，覆盖非零首键、重复时间和时间回折。新工程重开后再移动中间键，验证自动段继续联动、数值碰巧相同的手动段仍按手动规则编辑。运行 `cargo test --locked -p zipzi-project --test native_compatibility`。 |
| 3. 接入 SDK 和编辑器 | 覆盖七个骨骼分量、混选普通轨和骨轨、锁定邻段、切换模式、插删键、改时、套预设及 Undo/Redo。通过曲线视图和属性面板操作。在 `headless_tests::ui_performance` 分别验证手势起始、两次连续移动、释放和取消，检查候选、手柄、呈现的姿势和相关控件更新，无关轨道投影可复用。Local/Connected 共用同一命令与查询用例。[已有 SDK 往返用例](../../../crates/zipzi-sdk/tests/spine_fk.rs) · [骨骼 UI 性能测试](../../../crates/zipzi-editor/headless_tests/ui_performance/bone_bezier.rs) |
| 4. 验证交付给 Spine 的动画 | 构造自动、手动、阶跃混合且 X/Y 键时间不同的小夹具，分别走适用的 4.2 和 4.3 导出路径。逐段检查 JSON 的键数、控制点和分量。重导入后在键前后、采样点和采样边中点与导出前的骨骼求值对照。另用对应版本的 Spine runtime 对照局部姿势，记录单精度容差及最大误差。原生文档在导出前后的模式、内容和撤销历史一致。[现有骨骼夹具](../../../fixtures/animation_cpu/bone_bezier_authoring.json) |
