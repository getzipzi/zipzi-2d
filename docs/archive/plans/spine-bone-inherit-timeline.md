# Spine 骨骼继承模式关键帧

首期实现在独立分支 `codex/spine-slider-constraint` 的 `fe1bf4f4b`，验收记录见该提交的同名文档。

待实施，2026-12-04。首期目标是让编辑器直接导入带骨骼 `inherit` 轨道的 Spine JSON 和二进制骨架，正确播放、拖动时间轴，并在保存和重开 `.zipzi` 后复现相同姿势。时间轴上新建、修改继承键以及向 Spine 导出这种轨道留到后续。首期在导出检查中报告尚未支持的轨道，避免用户误以为导出的动作保留了切换效果。

## 复现与工作量

`spi_301210.skel`（Spine 4.2.20）可以解码，配套 atlas 和两张 PNG 也能读取。编译动画时，导入器把所有骨骼轨道的键都读成数值键，在 `inherit` 字段返回 `INVALID_SPINE`。临时移除继承轨道后可导入 98 个网格、14 个动作。原文件中有 166 根骨骼、3 个变换约束、86 个物理约束。[二进制轨道解码](../../../crates/zipzi-spine/src/binary/animation.rs) · [动画导入](../../../crates/zipzi-spine/src/clips.rs)

| 原文件中的动作 | 骨骼 | 验收时关注的切换（时间为近似秒数） |
| --- | --- | --- |
| `action1_end` | `tou_h_1` | 0 秒为 `noScale`，1.4 秒切回 `normal` |
| `action1_loop` | `tou_h_1` | 0 秒为 `normal`，6 秒切到 `noScale` |
| `action1_action` | `tou_h_1` | 3 秒有一个与设置姿势相同的 `normal` 键，仍须保留 |
| `start_action` | `L_shoubi_7`、`L_tui_1`、`R_shou_4`、`R_tui_3` | 四根骨骼在不同时间切换，分别检查各自的模式 |

初估 1–2 个开发日。已有五种静态继承模式、骨骼矩阵计算和离散键采样逻辑可以复用。主要工时在于让第一个世界变换和后续约束重算读取同一份当帧模式，以及核对 Spine 4.2 的约束结果。若参考运行时对照出现差异，应按约束类型单独定位后再更新估时。

## 轨道和播放规则

每个动作中，每根骨骼最多一条继承轨道。用稳定骨骼 ID 绑定目标，轨道和关键帧沿用现有 ID 机制。键保存时间和 `Inherit` 枚举，复用 `normal`、`onlyTranslation`、`noRotationOrReflection`、`noScale`、`noScaleOrReflection` 的源格式映射。JSON 关键帧省略时间时取 0，省略模式时取 `normal`。[原生枚举](../../../crates/zipzi-contract/src/skeleton.rs) · [Spine 字段映射](../../../crates/zipzi-spine/src/lib.rs)

单动作播放时，首键之前用该骨骼的设置模式。从键的精确时刻起，取最后一个时间小于等于播放位置的键，直至下一键。回拖、跳转、循环和切换动作都按目标时间重新采样。最后一个继承键参与动作时长计算，包括模式与前一个键相同的情况。Zipzi 自身的动作混合沿用离散通道的中点规则，目标权重达到 0.5 时切到目标动作的模式，目标动作没有该轨道时回到设置模式。[骨骼动画采样与混合](../../../crates/zipzi-animation/src/skeletal.rs)

## 实施顺序

1. **原生轨道与存储。** 在 `SkeletalChannels` 增加按骨骼 ID 索引的继承轨道，复用 `SkeletalKeyTrack`。接入统一轨道枚举、ID 分配、目标校验、动作复制及骨骼删除，避免留下悬空引用。工程编解码在 `tracks` 中增加对应的 `kind`。当前文档版本为 v47，建议本次升至 v48；旧工程读入时继承轨道集合为空。同步更新共享契约及受影响的生成产物。[轨道数据](../../../crates/zipzi-contract/src/skeleton/animation.rs) · [统一轨道视图](../../../crates/zipzi-contract/src/document/motion_tracks.rs) · [工程编解码](../../../crates/zipzi-project/src/codec/motion_tracks.rs)
2. **Spine 导入。** 在解析键之前按骨骼轨道名分派，`inherit` 读取枚举键，位移、旋转、缩放和剪切继续走现有数值解析。JSON 与二进制共用该分派。对未知模式、无效时间或找不到目标骨骼的输入报告动作、骨骼及轨道名；有问题的键不应被静默丢弃。[导入实现](../../../crates/zipzi-spine/src/clips.rs)
3. **逐帧求值。** 绑定动作时解析骨骼索引，采样时把模式覆盖传入当前姿势。初次计算世界矩阵、约束读回局部姿势、子树重算和物理步进均读取同一份有效模式。设置姿势保存在预备骨架中，没有继承轨道的动作复用现有路径；播放时不重建骨架。特别检查 4.2 的约束兼容标记：当前只根据设置模式判断哪些骨骼可能需要旧版局部姿势重建，实施时还须考虑轨道能切入的模式，并按当帧模式选择算法。[骨架求值](../../../crates/zipzi-core/src/skeleton/rig.rs) · [约束重算](../../../crates/zipzi-core/src/skeleton/constraints.rs) · [4.2 兼容判定](../../../crates/zipzi-spine/src/compat/legacy_pose.rs)

## 验收

| 检查 | 通过条件 |
| --- | --- |
| 最小 JSON 与二进制样例 | 自制父骨骼带旋转、非均匀缩放和反射的样例，子骨骼分别切换五种模式。两种入口生成等价轨道。增加仅含继承键的动作，核对时长和省略字段的默认值。 |
| 播放和约束 | 在每个键前、键当帧、键后对照对应版本 Spine 运行时的世界矩阵和受影响网格顶点。覆盖首键非零、末键保持、循环、回拖和切换到无轨动作。另测含变换约束的 4.2 样例；物理对照使用相同初始状态和固定步长。 |
| 原文件 | 从编辑器的 Spine 导入入口打开本地原件，得到 98 个网格、14 个动作，表中 4 个动作共保留 7 条继承轨道。以源键实际存储的浮点时间为边界核对头部与四肢动作。仓库回归测试使用自制小样例。 |
| 工程兼容 | 原文件导入后保存并重开，逐项比较目标骨骼、轨道及键 ID、模式、时间、时长和采样姿势。运行现有原生兼容性测试，覆盖受支持旧版本的打开、另存为当前版本、再次打开，并核对已有的版本及旧附件拒绝条件。 |
| 动作混合和导出提示 | 混合权重低于、等于、高于 0.5 时得到预期离散模式。带继承轨道的动作导出 Spine 时，预检能指出受影响的动作和骨骼。 |

建议将最小导入和保存重开用例放在现有 Spine 工程集成测试中，先运行 `cargo test --locked -p zipzi-project --test spine_workflows bone_inherit`（新增用例使用此前缀），再运行 `cargo test --locked -p zipzi-project --test native_compatibility` 检查格式兼容。
