# Live2D 导入时把旋转变形器转换为骨骼

**改造前的调研记录。** [受限嵌套并统一为 Bone](bone-unification.md)已实施，结果见[复验记录](bone-unification-verification.md)。本文的“当前”和“现有”均指调研时的实现。源码链接指向相应模块，原型细节请对照当时的提交。

调研基线为 `6549b174c`。范围是 `.model3.json` 所引用的 `.moc3` 和独立 `.moc3`，不含 Cubism Editor 的 `.cmo3`。下文的原型均在进程内运行，未接入产品。验收目标是保留任意参数输入下的形变、层级外观和回导能力。只需播放固定动作时，另见[混合模型烘焙导出](../../plans/mixed-model-export-baking.md)。

## 两种方案的实测差别

| 方案 | 做了什么 | 结果 | 边界 |
| --- | --- | --- | --- |
| 直接转换 | 将筛中的整条链写为 `BoneRecord`，把普通参数表改为 `SceneTrack::Bone`，重接子 Mesh 和 Warp，重新构造并校验文档 | 6 个文件中共 8 组、19 根骨骼，其中 16 根有参数表。原样本共 596 个 Rotation | 筛选刻意保守，19 是已验证数量，不能推断为上限。6 份文档都被现有 MOC3 导出预检拒绝 |
| 保留变形器采样，按依赖顺序计算骨骼 | 每个 Rotation 建一根运行时骨骼。复用普通关键形、BlendShape 和 Warp 求值，单独传递外观、启用和缩放 | 12 个含 Rotation 的文件全部跑通，覆盖 596 根骨、1,801 个 Warp 和 2,650 个 Mesh | 证明了混合求值的可行性。还没有把全部节点保存成可编辑的原生骨架，也没有验证接入 IK 和物理后的行为 |

**比较方法。** 使用 [MOC3 裸文件导入](../../../crates/zipzi-moc3/src/importer.rs)读取 5 个本地文件和 Cubism Native SDK 5-r.5 的 8 个样本。每个有转换的文件取默认值、全轴最小值、最大值、中点和 32 组固定种子的联合输入。用 Zipzi 当前 [FrameEvaluator](../../../crates/zipzi-core/src/evaluation/evaluator.rs) 的含隐藏几何结果作对照。比较同一 Mesh、同一顶点的二维欧氏距离，单位为模型坐标。没有比较纹理或最终屏幕像素，也没有与官方 Core 独立逐帧对照。

- 直接转换组有 26 个 Mesh 位于被转换的链下。216 组输入中，全帧最大顶点偏差为 0.008954，外观通道最大绝对差约为 1.8 × 10⁻⁷，启用、显隐与绘制顺序一致。
- 混合组共 432 组输入、4,138,236 次顶点比较，最大顶点偏差为 0.008954，出现在 Ren。最大旋转中心偏差为 0.006510，最大 Warp 控制点偏差为 0.007426。透明度、乘色、屏幕色、启用、显隐和绘制顺序一致。两组复用部分模型。抽样结果不保证所有参数组合或逐位一致。

## 真实文件里的层级

下表前三种父级互斥。「有 Warp 祖先」包含直接父级为 Warp 的情况。两个 Mao 来自不同文件，不能视为独立角色的随机样本。统计只描述这批文件。

| 文件 | Rotation 总数 | 无父级 | 父为 Rotation | 父为 Warp | 有 Warp 祖先 | 直接转换实测 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 大肥鱼 | 99 | 0 | 40 | 59 | 99 | 0 |
| Shirousagi | 1 | 0 | 0 | 1 | 1 | 0 |
| 本地 mao_pro | 59 | 4 | 49 | 6 | 40 | 0 |
| 另两个本地文件（其中一个无 Rotation） | 125 | 3 | 103 | 19 | 112 | 5 |
| Haru | 31 | 0 | 24 | 7 | 31 | 0 |
| Hiyori | 54 | 2 | 49 | 3 | 46 | 8 |
| SDK Mao | 60 | 5 | 49 | 6 | 40 | 0 |
| Mark | 7 | 2 | 2 | 3 | 5 | 2 |
| Natori | 52 | 1 | 47 | 4 | 46 | 0 |
| Ren | 22 | 4 | 13 | 5 | 17 | 2 |
| Rice | 80 | 5 | 69 | 6 | 69 | 1 |
| Wanko | 6 | 2 | 3 | 1 | 2 | 1 |
| **合计** | **596** | **28** | **448** | **120** | **508** | **19** |

**优先解决 120 个 Warp → Rotation 连接。** 它们决定了 508 个 Rotation（85.2%）怎样跟随上游形变。253 个 Rotation 所在路径上还存在更上层的 Rotation → Warp → … → Rotation。仅在骨骼求解前算一遍独立 Warp 无法处理这种交错结构。

## 哪些数据可以直接映射

Live2D 的[旋转变形器](https://docs.live2d.com/zh-CHS/cubism-editor-manual/making-and-rotation-of-rotationdeformer/)有旋转中心、基准角和缩放。Zipzi 的[导入坐标换算](../../../crates/zipzi-moc3/src/decoder/context.rs)已经处理 Y 方向、Warp 下的基准角修正和每条分支第一次 Rotation 的 PPU 换算。应从[解码后的姿势](../../../crates/zipzi-moc3/src/decoder/transforms.rs)出发，避免重复换算。

对于独立的 Rotation，或上游只有正等比缩放且无镜像的普通旋转链，[局部变换](../../../crates/zipzi-eval/src/deformers.rs)可以按以下规则写成 [BoneLocal](../../../crates/zipzi-contract/src/skeleton.rs)。

```text
x, y       = origin.x, origin.y
rotation   = base_angle + angle
scale_x    = reflect_x ? -scale : scale
scale_y    = reflect_y ? -scale : scale
shear_x, shear_y = 0, 0
```

该式适用于单个已采样姿势。父为 Warp 时必须先把 UV 原点和朝向解到模型空间。静态镜像可以写成有符号轴缩放，随参数切换的镜像需要保留离散选择。骨长只决定末端位置，不参与以上矩阵。直接挂接原局部 Mesh 和 Warp 就能做刚性跟随，无需生成顶点权重。

546 个 Rotation 有普通参数表，115 个有多轴联合绑定。现有 [Bone 关键形](../../../crates/zipzi-contract/src/model/scene_keyforms_meshes.rs)可以保留轴、样本 ID 和每个格点的绝对局部姿势。无需将参数动画拆成时间轴。保留多圈角度数值，按[现有网格](../../../crates/zipzi-eval/src/grid.rs)插值。编辑器已有的[骨形手柄长度、90° 显示偏移和参考缩放](../../../crates/zipzi-core/src/state/originals.rs)属于显示设置，不能再加到几何角度或缩放里。

直接转换原型从无父级的 Rotation 开始，整组检查。要求每个 Rotation 已启用、有 Part、正缩放、无镜像、外观中性、无 BlendShape。排除子树中再次出现 Warp → Rotation，或直接子 Warp 与 Rotation 的 Part 不同的组。生产转换还要检查 Part 启用链、参数范围外禁用及全部引用，不能把这个筛选当作无损判据。

## 全量转换需要保留的行为

**1. Warp 上的支点会移动，朝向也会改变。** [Cubism 的父子组合说明](https://docs.live2d.com/zh-CHS/cubism-editor-manual/combintion-of-parent-child-relation/)明确说明，Warp 带动下级旋转变形器整体移动、转向。Zipzi [映射原点并采样局部负 Y 方向](../../../crates/zipzi-eval/src/deformers.rs)，[再继承上层 Rotation 的缩放](../../../crates/zipzi-eval/src/transform.rs)。直接把 Warp 套到所有子顶点会改变子物体形状。

- 120 个直接连接里，70 个 Rotation 的局部原点在普通关键形之间发生变化，另有 24 个连接的直接父 Warp 带 BlendShape。两类可重叠。[现有 SurfaceAnchor](../../../crates/zipzi-eval/src/surface.rs)只在独立表面上采样固定点的相对位移和可选水平切线，限根骨，跳过 BlendShape，且拒绝骨骼驱动的上游 Warp。
- 实测 Haru 的 `B_CORE_00 → B_CORE_09`，其他参数保持默认。`ParamBodyUpper` 从 0 到 10，两个端点的支点均值为 (278.047, 1278.251)，参数为 5 时实际支点为 (277.791, 1278.725)，相差 0.539。只把原格点的世界姿势写成根骨关键形，键间就会漂移。

**2. 骨骼矩阵不包含所有继承信息。** [Rotation 插值](../../../crates/zipzi-eval/src/transform.rs)使用选中样本中的第一组镜像标志，连续混合原点、角度和带符号的缩放。普通骨骼将缩放逐通道插值，镜像切换时可能缩到零。父级镜像还会改变[普通骨骼的矩阵连乘](../../../crates/zipzi-eval/src/lib.rs)。

本批模型普通关键形没有镜像、负缩放或零缩放。另建两级合成用例，父级只镜像 X，子级原点 (1, 0)，两级角度均为 0，缩放均为 1。两种算法都将子原点移到 (−1, 0)，原 Rotation 的子 X 轴仍指向右，普通骨骼指向左。父级缩放为 −1 且无镜像时也测到同样差异。需要保留源方向和有符号缩放的组合规则。零缩放要另测反向编辑能否求逆。

**3. 外观、启用和增量需要独立传递。** 57 个 Rotation 的基础或普通姿势有非中性透明度，16 个有非中性乘色或屏幕色，31 个有 BlendShape，三项可重叠。[Cubism 融合变形](https://docs.live2d.com/zh-CHS/cubism-editor-manual/blend-shape/)和[当前增量求值](../../../crates/zipzi-eval/src/transform.rs)涉及位置、角度、缩放和外观。要保留受约束的增量累加、按单位限幅、父级启用及[外观合成顺序](../../../crates/zipzi-eval/src/grid.rs)。骨骼显示颜色无法代替这些通道。将上下级透明度在格点相乘后再插值也会出错，例如两者都从 0 到 1 时，中点应为 0.25，提前合并后变成 0.5。

**4. 所属 Part、几何父级与导出身份要分开。** 426 个直属 Rotation 的 Warp 中有 187 个与父级 Part 不同，另有 7 个 Rotation 没有 Part。当前 [BoneRecord](../../../crates/zipzi-contract/src/skeleton.rs)要求 Part。[空间父级校验](../../../crates/zipzi-core/src/model_validation/meshes.rs)允许 Mesh 跨 Part 挂骨，要求 Warp 与父骨同 Part，并禁止未转换的 Rotation 直接挂骨。不能静默挪动 Part 来绕过校验，可能改变启用关系。

## 调研时的候选方案

1. **保持文件边界。** 让 [Model3 与裸 MOC3 导入](../../../crates/zipzi-project/src/store/import.rs)共用现有解码结果。在普通形态和 BlendShape 都已解析后建立骨骼视图。每个源 ID 只对应一份可写姿势，保留 runtime ID、原父级、Part、基准角、原点精度和缩放单位。先允许选择、查询骨骼世界姿势和挂接，再决定是否写成原生骨骼。
2. **将骨骼和 Warp 放进同一份按依赖排序的求值计划。** 原型将 28 个顶层 Rotation 和 120 个 Warp 下的 Rotation 作为骨链起点，其余 448 个接父骨。Warp 下的起点每帧先采样上游晶格，再求骨姿势。骨骼下的 Warp 用父骨矩阵变换格点一次。顺序为局部参数及增量、父空间组合、子几何，最后处理 Glue。跨骨和 Warp 边界显式传递启用、外观和继承缩放。保留特殊镜像继承规则。
3. **先限制新增依赖，再开放完整编辑。** 目前[完整预览](../../../crates/zipzi-core/src/evaluation/evaluator.rs)先求骨架再算变形器，[共享播放](../../../crates/zipzi-eval/src/model/controls/scene.rs)也区分锚定与后续几何。两处应共用同一逻辑。新加 IK、物理、蒙皮或换父时检查循环，例如骨骼读取自己驱动的 Warp。拖动 Warp 下的骨根要能逆解到源 UV，遇到折叠或退化需报告不可解。
4. **回导作为默认启用前的门槛。** [当前预检](../../../crates/zipzi-core/src/cubism.rs)阻断原生骨骼及其驱动几何。优先在导出快照把仍可表达的姿势还原为 Rotation，交给[现有编码器](../../../crates/zipzi-moc3/src/encoder/transforms.rs)。对新增剪切、非等比缩放、权重、约束和直接骨轨逐项诊断。只移除预检会产生错误文件。

以上分步设想曾考虑先提供骨骼视图。最终方案直接写入原生 Bone，按 Warp 祖先决定能否参与蒙皮和约束，详见[实施顺序](bone-unification.md#实施顺序)。

## 验收与复核

- 重点回归大肥鱼的 Warp 与 BlendShape、两版 Mao 的外观与交错层级、Haru 的键间支点、Ren 的顶点误差。补齐镜像切换、负缩放过零、极小缩放、多圈角度、重复参数、格外采样、跨 Part 禁用、Glue 和蒙版。
- 对照默认姿势、所有相关格点和格内组合，再对照动作、表情、物理与最终像素。分别验证编辑、撤销、保存重开、SDK 与独立播放。若原生格式变化，覆盖 v22、v23、v24、v47、v48 及当前版打开、保存为当前版、重新打开。可逆编辑还要做 MOC3 导出再导入。
- 已运行的仓库回归包括 [Rotation 与刚性挂骨对照](../../../crates/zipzi-core/tests/skeletal_rig.rs)、[骨骼带动 Warp 子树](../../../crates/zipzi-core/tests/skeletal_rig.rs)、[嵌套镜像](../../../crates/zipzi-core/tests/transform_tests.rs)、[表面锚定](../../../crates/zipzi-eval/src/surface.rs)、[坐标与往返](../../../crates/zipzi-moc3/tests/import_tests/coordinate_units.rs)和 [BlendShape 与 Glue](../../../crates/zipzi-moc3/tests/import_tests/blendshape_glue.rs)，共 14 项通过。它们验证当前行为，原型尚无产品级回归。
