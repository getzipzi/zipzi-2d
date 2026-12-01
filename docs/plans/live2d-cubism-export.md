# Live2D 运行时与 Cubism 工程导出

## 2026-12-02 实施与验收

| 交付范围 | 结果 |
| --- | --- |
| motion3 | 按解析后的 Model、Parameter、PartOpacity 稳定分组。同组保留创建顺序。官方 Framework 对真实和虚拟 Part 参数、Pose 消费的对照通过。会改变不透明扩展语义的重排返回来源冲突。 |
| 预检和发布 | Core 枚举模型依赖、全部动作轨和事件。单文件按所选对象检查，整包检查所有将发布的场景。原生骨架、不可表达的事件或混合轨会阻断发布。Editor 展示损失、默认严格，用户修改画布后按新设置复查。显式纹理寻址在 MOC3 中阻断，在 CMO3 中报告损失。 |
| Mao 可编辑模型 | 修复 Rotation 子坐标单位和纹理输入变换。Cubism Editor 5.3 比较 15 个姿态、90,180 个顶点，最大误差 **0.011493 画布像素**，各姿态的绘制顺序全部一致。独立重建 6,012 个 UV，最大误差 **0.000720 纹理像素**。 |
| Mao 运行时模型 | 官方 Core 在默认参数下比较原始和导出的 MOC3，6,012 个顶点的最大误差为 **0.031431 模型像素**，位于 `ArtMesh176` 第 0 号顶点。 |
| CAN3 独立 Mesh | 支持根坐标空间内、落在场景帧上的阶梯排序及重置，以及按稳定顶点 ID 编址的线性局部偏移。偏移可与已有普通参数关键形叠加。混用同一 Mesh 的排序与变形、参数驱动排序、蒙皮、Glue 等未经验证的组合仍有预检阻断。Cubism 5.3 原生求值和另存后重开各检查了 62 个样本，排序和形状偏移均匹配。 |
| MOC3 与 motion3 独立 Mesh | 保留硬阻断。官方 Framework 对两条 Motion 做交叉淡化时，候选隐藏参数在 0.75 秒到达 0.5，两个动画端点的顶点偏移均为零，输出仍偏出 **12 像素**。排序也在原生切换阈值前改变。 |

复测 Mao 时，先构建官方探针，再让项目测试生成同一快照的模型和参考。CAN3 的原生另存测试使用新的输出路径。

```sh
cmake -S tools/validation/probes -B target/export-validation/framework \
  -DCMAKE_BUILD_TYPE=Release -DZIPZI_CUBISM_ROOT="$PWD/third_party/CubismSdkForNative-5-r.5"
cmake --build target/export-validation/framework --target zipzi_document_official_probe zipzi_framework_animation_cpu_probe
ZIPZI_OFFICIAL_CORE_PROBE="$PWD/target/export-validation/framework/zipzi_document_official_probe" \
  cargo test --locked -p zipzi-project --test mao_cubism -- --nocapture
uv run --locked python tools/validation/check_cmo3.py --editor '/Applications/Live2D Cubism 5.3' \
  --check-textures --expected-geometry target/mao-cubism-integration/expected-geometry.json target/mao-cubism-integration/editable/mao.cmo3
ZIPZI_FRAMEWORK_ANIMATION_PROBE="$PWD/target/export-validation/framework/zipzi_framework_animation_cpu_probe" \
  cargo test --locked -p zipzi-project --test motion_tests hidden_mesh_phase -- --ignored --nocapture
cargo test --locked -p zipzi-cmo3 --test can3 independent_artmesh
uv run --locked python tools/validation/check_cmo3.py --editor '/Applications/Live2D Cubism 5.3' \
  --expected-animation target/cmo3-acceptance/forms/expected.json --resave-animation target/cmo3-acceptance/forms/saved.can3 \
  target/cmo3-acceptance/forms/model.can3
ZIPZI_FORM_ANIMATION_RESAVE="$PWD/target/cmo3-acceptance/forms/saved.can3" \
  cargo test --locked -p zipzi-cmo3 --test can3 independent_artmesh
```

下方的基线取自 2026-12-01，在 `codex/spine`、HEAD `7b4fa6be` 的工作树上核对。建议先修普通 Motion 的运行时播放顺序，为两种整包导出建立一致的骨骼阻断规则，同时单独修复已在 Cubism Editor 5.3 复现的模型几何偏差。独立 Mesh 的排序、顶点动画可随后按目标格式扩展。

## 实施前的复现记录

| 用例 | 当前导出结果 | 用户可见的影响 |
| --- | --- | --- |
| 无骨骼 Motion，曲线内容相同，仅存储顺序不同 | 运行时包照原顺序写 `Curves`。将两条 PartOpacity 放在 Model 和 Parameter 前面，官方 Native Framework 在 0.5 秒读得 `ParamX = 0`。按 Model、Parameter、PartOpacity 排列时读得 `0.5`。 | 文件通过结构校验，播放时后面的参数和模型透明度曲线却没有生效。 |
| 无 Rig，Motion 只有一条独立 Mesh 排序轨 | 运行时返回 `SKELETAL_MOTION_NOT_REPRESENTABLE`。Cubism 严格模式拒绝，开启“允许有损”后成功。Cubism 5.3 能打开这对文件，Zipzi 重开 CAN3 后有 1 个场景、0 条轨道。 | 工程里有动作名和时长，但没有换序。Editor 导出框默认勾选“允许有损”。 |
| 普通 Mesh 和一个未绑定到几何的原生 Bone，没有 Motion | 运行时包成功。Cubism 严格模式拒绝，允许有损时只输出普通模型。已有骨骼父级或蒙皮的几何另有硬阻断。 | 同一工程在不同入口受到的限制不同。只查几何依赖会漏掉已经创作的骨骼数据。 |
| 只有事件的 Motion，事件带整数、浮点、字符串及音频信息 | motion3 只留下 `Time` 和作为 `Value` 的事件名。Cubism 严格模式也成功，重开 CAN3 后扩展载荷为空。 | 事件仍能触发，使用取值、音量或音频引用的逻辑会失去输入。只枚举轨道查不出这类损失。 |
| 无骨骼 Mesh，显式启用纹理重复采样，UV 跨出图像范围 | 两个导出入口都成功。CMO3 写固定的 `CLAMP_TO_BORDER`，重开后 Mesh 的 `texture_repeat` 为空。运行时包也没有记录逐 Mesh 的采样覆盖。 | 接收端使用自己的采样设置，越界 UV 的外观可能改变。本次验证了设置丢失，未对该样例做像素差分。 |

普通曲线的存储顺序与时间轴显示顺序独立。motion3 写出使用前者。官方 Framework 连续扫描三个目标区段，遇到另一类曲线便结束当前区段。CAN3 对原生姿态通道记录 Loss 后继续处理普通曲线，数值烘焙选项也不会补回独立 Mesh 动画。[motion3 写出](../../crates/zipzi-project/src/motion.rs#L623) · [官方 Framework 实现](https://github.com/Live2D/CubismNativeFramework/blob/5-r.5/src/Motion/CubismMotion.cpp) · [CAN3 场景编译](../../crates/zipzi-cmo3/src/can3.rs#L521) · [Editor 默认选项](../../crates/zipzi-editor/src/ui/export.rs#L77)

模型限制、事件载荷和纹理采样分别有独立入口。[MOC3 模型预检](../../crates/zipzi-moc3/src/encoder/validation.rs#L10) · [CMO3 有损策略](../../crates/zipzi-cmo3/src/export.rs#L624) · [原生事件载荷](../../crates/zipzi-contract/src/skeleton/animation.rs#L648) · [CMO3 纹理设置](../../crates/zipzi-cmo3/src/export/textures.rs#L101)

### Mao 模型对照

从本地 `mao_pro.model3.json` 导入，分别重导 MOC3 和可编辑 CMO3。对 MOC3，用官方 Core 在默认参数下比较原包和重导包的全部 6,012 个顶点，最大位置差为 **0.032 模型像素以内**。对 CMO3，用本机 Cubism Editor 5.3 的模型实例比较 15 个姿态。绘制顺序全部一致，位置最大差为 **276.64 画布像素**，出现在默认姿态的 `ArtMesh152` 第 6 号顶点（从 0 计）。同一顶点在源 MOC3 的官方 Core 和 Zipzi 中相符，Zipzi 读回自己的 CMO3 也相符。这个误差需要在真正的 Cubism 模型实例上验收。[Mao 样本门禁](../../crates/zipzi-project/tests/mao_cubism.rs) · [Cubism 原生几何探针](../../tools/validation/cmo3/ReadCmo3.java#L147)

复现时需先统一坐标系。现有 Mao 测试按导入画布原点 `(2900, 4200)` 生成参考，而 CMO3 自动边界算出的原点是 `(4166, 7766)`。上面的 276.64 已扣除这项平移。独立运行纹理初始化校验，`ArtMesh279` 第 10 号顶点的最大 UV 偏差为 **0.071 纹理像素**，高于仓库门槛 0.05。几何与 UV 需要各自保留测量。[参考坐标生成](../../crates/zipzi-project/tests/mao_cubism.rs#L90) · [实际导出画布](../../crates/zipzi-cmo3/src/canvas.rs) · [纹理重新初始化校验](../../tools/validation/cmo3/ReadCmo3.java#L97)

进一步把导出画布固定为源尺寸和原点，默认姿态仍有 272.67 像素最大偏差。再移除 BlendShape、Glue 和物理，使用该副本重新计算参考，偏差仍为 272.67。适合先查普通变形器链的形状、坐标空间和旋转，具体出错的变换仍待定位。[普通形状的模型投影](../../crates/zipzi-core/src/state/evaluation.rs#L198) · [CMO3 变形器写出](../../crates/zipzi-cmo3/src/export/scene.rs#L188)

## 按导出范围判定

| 原生内容 | Live2D 运行时包（MOC3、motion3） | 可编辑工程（CMO3、CAN3） |
| --- | --- | --- |
| Parameter、PartOpacity、Model Opacity、普通字符串事件 | 延用数值曲线和事件编码，按输出曲线的目标类型稳定分组。PartOpacity 保留其运行时 ID，覆盖真实或虚拟控制参数与 Pose 的组合。 | 延用参数属性、部件可见性、模型透明度及事件。分别检查同属性轨碰撞、同帧事件、帧量化。 |
| Model EyeBlink、LipSync、未解析的导入标签 | 保留已知效果及其 model3 参数组。未解析项区分可回写的原始标识与实际可播放的通道。 | 当前实现省略这些曲线且会报告 Loss。要保留效果，需专门映射效果属性或合成受影响的参数曲线。 |
| 普通参数驱动的 Mesh、Part、Warp、Rotation、BlendShape、Glue | 沿用 MOC3 模型绑定和已有版本检查。 | 沿用 CMO3 模型绑定。修复并验证真实 Editor 的几何求值。Rotation deformer 的骨形手柄属于该兼容路径。 |
| 独立 Mesh 排序、未蒙皮 Mesh 的逐顶点变形 | 第一阶段阻断并报告 Mesh 和轨道。后续可试验在导出副本生成参数及 MOC3 keyform，再由 motion3 驱动。单独导出 motion3 时无法新增配套模型绑定。 | 第一阶段同样阻断。后续优先试验 CAN3 原生 Form Animation，可表示对象绘制顺序和形状。同步实现导入、Cubism 保存及重开。 |
| 原生 Bone、骨骼父级、蒙皮、Slot/附件、Skin、骨骼约束及有关的动画 | 整包硬阻断。 | 整包硬阻断，包括“允许有损”模式。 |
| 带原生扩展载荷的事件 | 单独检查事件值、音频和投递语义。第一阶段阻断会丢失有效载荷的导出。 | 同左。普通字符串事件继续走现有通路。 |

单个 motion3 只检查选中的 clip 及其引用。即使项目中另有骨架或不支持的 clip，独立的参数动作仍可交付。模型单文件只检查模型及该格式已声明的附带资源损失。整包检查所有将发布的模型、动作、事件和依赖，可编辑工程还要检查 expression 内嵌的源场景。保留的 `binding_name` 或空轨需和实际骨骼使用、有效关键帧分别判断。含 Slot 和独立 Mesh 的混合排序键应整体判定。原有 Cubism 物理和 Pose 资源仍按目标格式各自的规则处理。[统一轨道视图](../../crates/zipzi-contract/src/document/motion_tracks.rs#L146) · [目标与键载荷校验](../../crates/zipzi-core/src/skeleton/animation.rs#L77) · [单动作现有兼容用例](../../crates/zipzi-project/tests/spine_workflows.rs#L402) · [Cubism Form Animation](https://docs.live2d.com/en/cubism-editor-manual/create-form-animation/)

## 实施顺序与验收

1. **先修曲线顺序和导出限制。** 在 motion3 生成阶段按解析后的目标稳定分组，保留同类曲线的执行顺序。原生 `track_order` 继续服务时间轴展示。用官方 Framework 验证任意创建顺序、同目标的多条曲线、与 Part 同名的真实参数，以及 Pose 对控制值的消费顺序。对于带未知扩展的导入动作，若无法确定重排是否安全，应保留来源指纹并提示具体冲突。为模型与动作增加不能由“允许有损”绕过的阻断，用例覆盖纯骨架、骨骼父级、权重、无 Rig 排序、混合轨、仅事件和纯参数单动作。断言拒绝发生在读取图像、写目标目录之前。
2. **统一枚举，保留目标格式自己的转换。** 在 Contract/Core 复用 `all_tracks()`，穷举 `MotionTrackView`、曲线目标和具体载荷，并单独枚举 clip 事件。模型用冻结快照查询原生记录及绑定。MOC3、motion3、CMO3、CAN3 分别决定直接写出、数值转换、可接受损失或阻断，Project 组合成一次导出的报告。诊断携带格式、对象、clip、track 或 event ID，排序键还能列出实际 Mesh/Slot。Editor 在提交前展示阻断，让用户看到普通损失后再选择是否继续。SDK、单文件编码和最终发布执行同一规则。motion3 沿用段数预算、Auto Smooth、Frame Step、循环尾和 opaque 来源检查。CAN3 将准备好的场景交给写出器，避免当前配对导出重复编译场景。[运行时包计划](../../crates/zipzi-project/src/package/plan.rs#L191) · [配对导出](../../crates/zipzi-cmo3/src/can3.rs#L133) · [SDK 作业准入](../../crates/zipzi-runtime/src/runtime/tasks.rs#L408)
3. **单独修 CMO3 模型保真度。** 先用实际导出画布生成 Mao 参考，围绕 `ArtMesh152` 缩小 Rotation/Warp 父链用例，分别比较默认和参数极值下的顶点。用 `ArtMesh279` 单测图像放置、纹理输入变换及 Cubism 重建 UV。显式采样模式带来的差异应在导出前报告。保留普通模型的 MOC3/Core 对照，以及 CMO3 的纹理、几何和最终绘制顺序三项独立验收。
4. **再支持独立 Mesh 通道。** 先选只有两张 Mesh 的排序样例，比较首键前、键时刻、空覆盖重置、循环、同优先级和已有参数排序。第二个样例增加按顶点 ID 编址的局部变形，并与已有 keyform 同时播放。CAN3 导出的动作在 Cubism Editor 里应可编辑，保存重开后仍能采样。运行时方案需要在官方 SDK 中对照淡入淡出、动作叠加后的结果，并限制新增参数、keyform 和采样数。首批可实现的子集以这些对照结果决定。[排序与变形的创作契约](unified-motion-tracks.md) · [CAN3 当前导入边界](../../crates/zipzi-cmo3/src/import/animation.rs#L122)

### 复查入口

以下命令从仓库根目录运行。Mao 用例使用本地已安装的样本。纹理命令使用本次核对时的 Cubism 安装路径。几何探针的 `--expected-geometry` 接受以导出画布为基准的参考。

```sh
cargo test --locked -p zipzi-project --test motion_tests --test cubism_tests
cargo test --locked -p zipzi-project --test spine_workflows cubism_exports
cargo test --locked -p zipzi-project --test native_compatibility standalone_mesh_order_keys_can_play_without_a_rig
cargo test --locked -p zipzi-project --test mao_cubism
uv run --locked python tools/validation/check_cmo3.py --editor '/Applications/Live2D Cubism 5.3' --check-textures target/mao-cubism-integration/editable/mao.cmo3
```
