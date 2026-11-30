# Spine 单 Mesh Slot 合并方案

目标是导入时将符合条件的 `Bone → Slot → Mesh` 折叠为 `Bone → Mesh`。保留 Mesh 本身、蒙皮权重、默认姿势和全部动作中的表现。默认保留源层级，在「偏好设置 → 导入设置」开启合并后，对之后导入的 Spine 模型生效。

**基线与依赖。** `codex/spine` 的 `a4d18113`（文档 v39）提供 Spine 导入、Bone 下的刚性 Mesh 和现有 Slot 求值。上一轮的偏好设置及保守合并原型已单独 stash。原型可供复用和对照。候选识别、保留原因和树归属可在此基线上独立开发。动态换序的 Slot 要等 [Motion Track 重构](unified-motion-tracks.md)提供支持独立 Mesh 的排序轨道、求值和持久化后再合并。[工程导入入口](../../crates/zipzi-project/src/spine.rs) · [Spine 动作导入](../../crates/zipzi-spine/src/clips.rs)

## 样本与现象

样本为 `models/local/char000202/char000202.skel`，SHA-256 为 `f25682054b41a879ea1852525b9639330315e618245940f32c0f83c429cd587b`。历史测量使用暂存原型的同一工程导入入口，分别开启、关闭合并并写出 v40 归档。两份均有 **132 个 Slot、140 个 Mesh**。其中 120 个 Slot 只有一个 Mesh，10 个有两个，2 个为空。

`leg_R_2` 是刚性绑定样例。它和 `Cloak_shoulder_(L)_1` 的 setup 优先级分别是 16、128，在约 0.4 秒时变成 17、5，1.1 秒时变成 16、110。每个键都记录了 132 项。验收要同时检查**各对象实际优先级和整组最终绘制次序**，单看腿与披风的相对位置会漏掉错误，因为披风自己也换了顺序。

`Cloak_6_idle` 是独立的蒙皮样例。它位于 `hood_center` 的 Slot 下，Mesh 受多根骨骼影响。暂存原型会保留它的 Slot。即使先支持动态排序，这个 Mesh 仍需解决树归属与几何空间的区别。两个样例应分开验收。[网格导入](../../crates/zipzi-spine/src/regions.rs)

## v42 实测

同一份 `char000202.skel` 分别开关合并导入，保存为 v42 后重新打开。Slot 从 132 个降到 78 个，Mesh 均为 140 个。54 个合并项里有 53 个 Mesh 保留蒙皮绑定。源 Slot `Cloak_6_idle` 的唯一成员名为 `Cloak_6`，合并后树归属仍为 `hood_center`。源 Slot `leg_R_2` 的绘制优先级由其同名 Mesh 接收。

保留的 78 个 Slot 按首个适用原因计数：2 个为空，10 个有多个成员，7 个在 setup 隐藏，41 个有附件切换轨，16 个有颜色轨，2 个使用导入的 packed deform 轨。最后两个是 `Cloak_7_idle` 和 `Cloak_4`，现有 packed deform 轨通过 Slot 成员绑定几何。

按 30 fps 采样两条动作，并加入换序键前后相邻的浮点时间。setup、`idle` 的 102 个时刻以及 `motion` 的 56 个时刻，全部 Mesh 的优先级、渲染序号、可见性及整份绘制命令列表一致。顶点坐标按每轴 0.0001 个模型单位比较。两条换序键各保留 78 个 Slot 条目并改写了 54 个 Mesh 条目。

复测命令为 `cargo test --locked -p zipzi-project --test spine_workflows char000202_merged -- --ignored --nocapture`。[完整模型回归](../../crates/zipzi-project/tests/spine_workflows.rs)

## 候选识别与处理

在一个导入草稿中完成下面的操作。先扫描全部皮肤、动作和约束建立引用表，再确定映射，避免实体删除顺序影响后续判断。

1. 统计 Slot 的全部成员。默认皮肤下 setup 必须选中唯一的 Mesh，其他皮肤配置及可激活骨骼都要能维持相同显示结果。空 Slot、多成员和控制形状保留。
2. 检查附件显隐、动态颜色、路径约束目标、序列帧和共享变形来源。仍有行为依赖 Slot 身份时，保留该 Slot，并在测试或诊断中给出原因。
3. 对可合并者保留 Mesh ID，把静态颜色、透明度和初始绘制顺序折入 Mesh，记录 `Slot ID → Mesh ID`。刚性 Mesh 可直接使用骨骼几何父级，加权 Mesh 遵循下节的树归属规则。
4. 用映射改写每条动作的排序键，清理已消化的皮肤条目。确认映射后的引用、同 Part 约束、绘制组和并列顺序有效，再移除对应 Slot 并发布。无法等价处理的候选沿用源结构。

### 排序映射示例

以 `leg_R_2` 为例，导入时先确定该 Slot 的唯一 Mesh，再把 setup 值 16 转给它，把两条排序键中该 Slot 对应的目标改成 Mesh，分别保留 17 和 16。同一键上的其余条目、轨道和键 ID、键时间均保持。先在草稿上建立完整映射，再一次性发布。其余附件可切换的 Slot 继续作为一个绘制成员参与排序。

### 多骨骼蒙皮与树归属

Core 目前要求带蒙皮的 Mesh 位于模型空间，几何父级为空，绑定骨骼都属于 Mesh 的 Part。若把树归属直接写进几何父级，现有校验会拒绝，绕过校验还可能对同一顶点再施加一次骨骼变换。[Rig 校验](../../crates/zipzi-core/src/skeleton/rig.rs) · [蒙皮](../../crates/zipzi-core/src/skeleton/skinning.rs) · [Mesh 求值](../../crates/zipzi-core/src/evaluation/meshes.rs)

建议为需要在骨骼树中归类的加权 Mesh 增加可选的**树归属骨骼 ID**。沿用 Mesh 的 Part、顶点和蒙皮绑定，几何父级继续为空。原本刚性挂骨的 Mesh 仍可从几何父级得到树位置。仅在归属独立于几何父级时写额外字段，同一 Mesh 只显示一次。现有 `HierarchyOrder` 仅保存同层排序，不能据此推回归属骨骼。[层级顺序契约](../../crates/zipzi-contract/src/document/state_and_pose.rs) · [当前视口隔离逻辑](../../crates/zipzi-editor-core/src/viewport/isolation.rs)

归属骨骼必须存在且与 Mesh 同 Part。拖动归属只改树位置，改变绑定走显式蒙皮操作。删除归属骨骼时，单纯归属关系可以清除并回落到 Part；同一骨骼若也被权重引用，继续执行既有依赖审阅。验收同时覆盖树、选中隔离、画布拾取、权重编辑和保存重开。

## 实施顺序与验收

| 阶段 | 改动 | 通过条件 |
| --- | --- | --- |
| 1．导入基线 | 从暂存原型中按需取用导入选项、成员检查和刚性合并逻辑，接入真实编辑器导入入口。保留关闭开关的对照路径。 | 小型 fixture 分别覆盖静态着色、默认隐藏、换皮、多附件、控制形状和动作切换；对每个 Slot 给出合并结果或保留原因。 |
| 2．加权 Mesh | 在原生模型和骨骼树中实现稳定的归属骨骼引用，同时保留原生蒙皮空间及逐影响项数据。若需新增持久化字段，独立验证受支持版本的打开、保存和重开。 | `Cloak_6_idle` 出现在预期骨骼下；各顶点在两条动作中的世界坐标与关闭合并时一致。树操作、拾取和隔离可用。 |
| 3．动态排序 | 接入 Motion Track 的类型化排序目标并在所有动作中应用映射，沿用重构定义的稀疏键和空键规则。 | `leg_R_2` 合并后保持原键时刻、数值和最终绘制列表。其余 Slot 在换装时继续控制当前显示成员，跨组及同优先级排序保持稳定。 |
| 4．真实导入回归 | 打通偏好、导入、动画播放、普通保存和重开。 | 输出合并数与逐类保留原因。无损性按全模型逐帧验证；120 个单成员 Slot 只是候选数。 |

复测时分别开启、关闭 Spine 合并选项，重新导入同一份源文件并另存。以源对象映射对齐两份归档，避免随机 UUID 干扰比较。对每条动作的显示帧及离散键前、键上、键后采样，比较可见 Mesh、整组绘制次序、颜色和顶点世界位置。离散值须相同，几何采用既有求值测试的浮点容差；同时检查循环、混合、随机 seek 和重开。将小型可提交夹具用于 CI，本地角色用于补充验收。[Spine 导入测试](../../crates/zipzi-spine/tests/bones.rs) · [Core 骨骼求值测试](../../crates/zipzi-core/tests/skeletal_rig.rs) · [原生兼容测试](../../crates/zipzi-project/tests/native_compatibility.rs)
