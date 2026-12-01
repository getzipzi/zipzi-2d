# SDK Observe 观察与诊断方案

本方案在 `codex/observe-diagnostics` worktree 中实施。脚本现在可以读出肘、腕的位置，并在袖口图上标出同一条骨链。其余诊断用于定位袖口的遮挡层、变形绑定、编辑前后的变化和需要复查的动画时刻。CPU 数值查询走 `session.samples()`，需要合成语义的诊断走 GPU `session.observe()`。两张已生成图像的比较可在客户端完成。

## 当前能力与缺口

在提交 `1bfc1ae9` 上用 Python Local 做了最小验证。在空场景里创建一个 Part 和两根有父子关系的骨骼，用相同参数、ROI 和分辨率在创建前后各渲染一次。`session.query()` 能读回两条 `BoneRecord`，两次 PNG 字节相同，`drawable_bounds` 均为空。`samples()` 的几何结果含有 drawable、deformer 和 Slot 成员，缺少逐骨姿态。在有蒙皮的模型上，骨骼变换已经参与网格求值，PNG 可以呈现变形后的外观。[对象查询](../../crates/zipzi-runtime/src/query.rs) · [当前几何帧](../../crates/zipzi-contract/src/evaluation.rs) · [网格求值](../../crates/zipzi-core/src/evaluation/meshes.rs)

| 脚本要回答的问题 | 已有依据 | 需要补充的能力 |
| --- | --- | --- |
| 这一帧的肘、腕在哪里？ | 骨骼记录含父骨、长度、继承方式和 setup 局部姿态。 | 读出求值后的骨根、骨尖、模型空间变换及本帧状态。 |
| 骨链跟袖口是否对齐？ | 可以渲染完整合成图，叠加选定 Mesh 的线框、顶点和稳定顶点 ID。 | 在同一 ROI 上显示骨链，也能画出没有关联 Mesh 的控制骨。 |
| 袖口上哪个点受前臂影响？ | Mesh 记录按顶点保存骨骼 ID、权重和骨局部绑定点。几何命中可返回三角形的稳定顶点 ID。 | 将选中顶点的绑定记录与本帧位置关联，并绘制单骨权重图。 |
| 手腕为什么没有到达预期位置？ | 可以查询约束定义。求值器知道本帧受约束直接控制的骨骼。 | 查询所选骨骼实际参与的约束、目标及有效混合通道。 |
| 点到的像素由哪些对象画出？一个部件露出了多少？ | `SpatialQueryHits` 给出几何候选。`drawable_bounds` 是投影包围盒，质量报告中的覆盖率取样自源纹理 UV。 | 结合纹理透明度、遮罩、遮挡和 Offscreen 合成查询点或区域，返回候选层、可见轮廓与面积。 |
| 能否单看袖口，或让镜头跟随袖口？ | `topology.targets` 选择诊断层，底图仍是整场合成。现在可先查几何范围，再手工构造每次调用的 ROI。 | 按 Mesh 或 Part 隔离渲染并保留合成依赖，支持跨帧固定视野和逐帧跟拍。 |
| 一个异常三角形是由哪里驱动的？ | 有线框、拉伸热图、翻折指标。CPU 几何帧还有已求值的 Warp 控制点和 Rotation 基。 | 绘制变形器控制笼，从稳定顶点追到本帧参与的参数、绑定、关键形态和后续形变。 |
| 两次编辑改到了哪里？ | 可用固定 ROI 各出一张 PNG。逐三角形的质量指标以同一来源的默认姿态为基准。 | 比较指定参考与当前结果，生成并排图、洋葱皮、差异热图、变化范围和分区指标，也能把多帧排成拼图。 |
| 两个采样点之间有没有坏帧？ | 目前只检查调用方指定的姿态或时间点。 | 在给定参数或时间区间内自动补采样，返回异常样本、已检查范围和剩余不确定区间。 |

骨骼能力按 P0–P2 交付。下文的通用诊断分别说明像素归属、取景、形变追踪和比较怎样接入这两个入口。表中“已有依据”指盘点时的基线。当前 worktree 的实现入口与限制如下。[空间查询](../../crates/zipzi-contract/src/spatial.rs) · [当前观察视图](../../crates/zipzi-contract/src/observation.rs) · [质量指标与源纹理覆盖](../../crates/zipzi-contract/src/authoring/sampling_quality.rs)

## 实现入口

| 问题 | 当前调用 | 返回结果与边界 |
| --- | --- | --- |
| 骨链、关节和姿态 | `SampleRequest.bones`、`ObservationView.bones` | CPU 返回骨骼记录。PNG 支持骨架、局部轴、名称、隐藏和未激活过滤。帧头记录选中数和图层设置。 |
| 权重和变形过程 | `ObservationView.skin_weights`、`SampleSkinWeights(trace=True)` | 逐骨热图附统计摘要。顶点按请求顺序返回最终位置和所有影响项。追踪另给基形、普通关键形态、BlendShape、蒙皮与 deform 后、父空间后的选中位置和实际 Glue 步骤。 |
| 骨段命中、取景和约束 | `SpatialQueryBoneHits`、`SpatialQueryBoneBounds`、`SpatialQueryBoneConstraints` | 在 `frames[i].spatial` 按请求顺序返回结果。约束包含实际目标、路径成员和本帧有效通道。 |
| 隔离、像素和控制笼 | `ObservationDiagnostics(isolate=…, pixels=…, deformers=…)` | 支持按 Mesh 或 Part 隔离、半开矩形查询和控制笼叠加。普通 source-over 返回区域可见像素的逐行区间 `[y, x0, x1)`。复杂混合或 Offscreen 返回支持状态，可用 `without_mesh` 测量色差。 |
| 固定取景与逐帧跟随 | `zipzi.inspection.observe_framed` | 几何取景适用于 Mesh、Part、骨链。Mesh 和 Part 也可用 `visible_region` 限定初始视图内的可见像素测量区域。 |
| 图像和几何对比 | `compare_packets`、`montage`、`geometry_samples`、`compare_geometry` | 支持指定参考、ROI 配准、alpha 与背景色差、可见轮廓分区、分页拼图、顶点位移与三角形拓扑检查。图像处理使用可选依赖 `zipzi[inspection]`。 |
| 动画和参数路径 | `scan_interval` | 用单帧输入函数描述路径，可传入已知关键位置和图像指标。结果含采样值、触发项、最坏样本、剩余细分区间与停止原因。 |

像素探测的一次调用接受一个区域。单帧最多测量 65,536 个区域像素、64 次额外渲染及 64,000,000 个额外渲染像素，轮廓最多 16,384 条扫描线区间。各层覆盖值取自隔离渲染的 RGBA8 读回，剩余贡献以该精度计算。完整结果仍受 Job 和帧头字节预算约束。复杂合成可读取最终 RGBA 与禁用 Mesh 后的差异。来源或 Draft 序号在多次调用之间变化时，调用会按 Runtime 现有规则返回错误。取景遇到单点或单轴范围时，对退化轴各补 0.5 个模型单位。区间扫描每个位置提交一个单帧任务，按预算在任务之间响应取消。下方验收矩阵保留跨设备及复杂模型的复验场景。

## P0　同帧姿态和骨架图

为 `SampleRequest` 增加可选的 `bones: BoneSelection`，为 `ObservationView` 增加可选的 `bones: BoneOverlay`。两个入口接受同一种骨骼选择，继续使用既有 `SampleInput`、Published 或 Draft 来源以及帧序号。数值采样可独立运行在 CPU 宿主。以下调用可在支持 GPU 观察的宿主运行。

```python
import json
from zipzi import values as v
from zipzi.docs.recipes import observation_packets, read_all

source = session.source
pose = v.SampleInputAnimation(times=(0.25,), motions=((arm_clip_id, 0.0),))
chain = v.BoneSelection(ids=(upper_arm_id,), include_descendants=True)

# 从 Job 的 JSON blob 读取 frames[0]["bones"]。
with session.samples(v.SampleRequest(input=pose, bones=chain), source=source) as job:
    job.wait()
    with job.blob() as blob:
        frame = json.loads(read_all(blob))["frames"][0]

view = v.ObservationView(
    width=512, height=512, roi=arm_roi,
    bones=v.BoneOverlay(selection=chain, labels=True),
)
with session.observe(pose, view, source=source) as job:
    job.wait()
    with job.blob() as blob:
        header, png = observation_packets(read_all(blob))[0]
```

**选择与身份。** 省略 `bones` 走普通采样或渲染。显式请求时，`ids=None` 选择全部骨骼，空序列选择零根。`include_descendants` 默认关闭，打开时纳入所列骨骼的所有后代。结果去重并按作者骨序返回，未知 ID 返回带该 ID 的错误。逐骨结果使用持久骨骼 ID。即使父骨在选择范围之外，仍返回真实的 `parent_id`。无骨场景的全选请求返回空数组。[现有数据包读取示例](../../crates/zipzi-python/client/python/zipzi/docs/recipes.py)

| 每帧逐骨字段 | 语义 |
| --- | --- |
| `bone_id`、`parent_id` | 与同一来源的 `BoneRecord` 对应。名称、setup、长度等静态数据可按 ID 查询。 |
| `local_before_constraints` | 本帧送入约束求解器的局部姿态。保留平移、旋转、缩放和剪切。参数绑定与已采样的动作混合均已生效。 |
| `world.origin`、`world.x_axis`、`world.y_axis` | Core 的最终二维仿射基，采用 X 向右、Y 向上的模型坐标。`origin` 即骨根。完整保留镜像、非均匀缩放及剪切。 |
| `tip` | 同坐标系中的骨尖，按 `world.point([bone.length, 0])` 计算。该点可位于子骨根部以外。长度为零时与骨根重合。 |
| `active`、`directly_constrained` | 前者表达当前 Skin 组合下的骨骼激活状态，后者沿用 Core 对本帧直接约束的判定。父骨受约束带来的继承运动不设置子骨的直接约束标记。 |

**绘制。** 默认在合成图上画骨根、骨段与骨尖，穿过纹理遮挡。可打开名称标签、局部轴，或切换为纯骨架图。零长度骨保留关节点。默认绘制激活且未设置 `BoneDisplay.hidden` 的骨，分别提供包含隐藏骨和未激活骨的选项，未激活骨使用可辨识的虚线。显示设置只影响绘制，CPU 查询仍可读回选中骨的状态。标签拥挤时先省略标签，保留骨段与关节。骨架与 Mesh 顶点共用现有 ROI 到像素的映射。[骨骼仿射基](../../crates/zipzi-core/src/skeleton.rs) · [编辑器骨尖与显示计算](../../crates/zipzi-editor-core/src/picking/scene.rs) · [Observe 视图映射](../../crates/zipzi-observe/src/view.rs)

**接入求值器。** Core 的 `EvaluatedRigPose` 已在同一次求值中捕获局部姿态、最终世界矩阵、直接约束标记和 Slot 选择。将可选的姿态捕获与既有的“保留隐藏几何”选项组合，再用本次 `RigPoseInput` 取得激活标记。参数采样和组合播放都从这条路径投影结果。动画观察必须沿用 `MotionPreview` 的活动片段、淡入淡出和骨骼物理历史。用帧头的最终参数重新求值会丢掉这些输入。Editor 的原始片段编辑预览可用来对照捕获方式。[Core 帧求值](../../crates/zipzi-core/src/evaluation/evaluator.rs) · [组合播放](../../crates/zipzi-animation/src/motion_preview.rs) · [原始片段编辑预览](../../crates/zipzi-animation/src/motion_editing_preview.rs)

## P1　单骨权重与顶点明细

`ObservationView.skin_weights` 指定一个 `mesh_id` 和一个 `bone_id`。按稳定顶点 ID 关联创作绑定与当前求值位置，对同顶点、同骨的所有 influence 求和，再在当前三角形内插值着色。色标固定为 0–1，超出色标的正值饱和显示，数值结果保留原值。默认图层从下至上依次为模型、权重、拓扑、骨架，可在袖口线框上同时读到顶点 ID 和骨段位置。[蒙皮数据结构](../../crates/zipzi-contract/src/skeleton.rs) · [权重求值](../../crates/zipzi-core/src/skeleton/skinning.rs)

**图像和数值共用同一来源。** 调用为 `ObservationView(..., skin_weights=ObservationSkinWeights(mesh_id=mesh, bone_id=bone))`。每一帧的 PNG 都在最终网格位置画单骨热图，固定色标从蓝（0）到红（1）。帧头的 `skin_weights` 摘要返回 Mesh ID、Bone ID、绑定类型、直接空间父骨 ID（如有）、顶点总数、正权重顶点数及按骨汇总后的原始最小值和最大值。空的或没有显式蒙皮权重的网格使用空范围；刚性父骨通过绑定类型表达。可见状态与绑定权重分开报告，隐藏网格默认只给摘要。摘要不重复整张绑定表。

脚本要读取精确数值时，以同一 `source` 和 `SampleInput` 调用 `SampleRequest(..., skin_weights=SampleSkinWeights(mesh_id=mesh, vertex_ids=(vertex_id,)))`。按请求顺序返回顶点 ID、本帧模型空间坐标和全部原始影响项。热图的顶点值可以用同骨影响项的原始权重之和复算。未知 Mesh、Bone 或顶点 ID 返回明确错误，省略选项保持原有包格式。

给 `samples()` 增加按 Mesh 和一组稳定顶点 ID 查询绑定明细的能力。结果包括本帧最终顶点位置，以及原始顺序的 `influence_id`、`bone_id`、`bind_local` 和 `weight`。权重图上的 0 既可能对应缺项，也可能对应已有局部绑定点的显式零权重项。绑定明细应保留原始稀疏布局，只返回实际存在的项，包括零权重项、同骨多项及四项以上的绑定。这能解释两个顶点刷到相同权重后为何产生不同位移。直接挂在骨骼空间下的刚性 Mesh 标记为 `rigid_parent` 并返回父骨 ID。其余无蒙皮记录的 Mesh 标记为 `unweighted`。分类依据是几何绑定与空间父级，Slot 或树中的组织归属单独读取。

权重图用于解释绑定分布。某顶点的最终位置还会受到绑定点偏移、动画 deform、空间父级及 Glue 的影响。需要解释位移时，使用同一来源的姿态、绑定和最终几何作对照。[Mesh 与 Glue 的求值顺序](../../crates/zipzi-core/src/evaluation/evaluator.rs) · [配权操作与稀疏布局](editor-sdk-authoring.md#m1-骨骼配权的现行行为与迁移问题) · [骨骼权重工具设计](../archive/plans/bone-weight-tool.md)

## P2　骨段拾取、取景与约束追踪

- **骨段命中。** 扩展 CPU 空间查询，输入模型坐标、模型单位半径和骨骼选择，按到有限骨段的距离返回候选 ID、最近点和距离。零长度骨使用点距离，重合候选按作者骨序稳定输出。客户端可通过帧的视图缩放把像素容差换算为模型单位。
- **骨链取景。** 查询选中骨根与骨尖的模型空间包围盒，空选择返回空范围。单点或单轴范围由调用端补足正的视野宽高后提交 ROI。动画多帧可取范围并集，保持各帧相机一致。
- **约束追踪。** 对所选骨骼，按求解顺序记录本帧实际应用的约束 ID、类型、受控骨、目标和该类型的有效通道。IK 目标可引用骨，Path 目标引用 Slot 及本帧选中的路径成员。物理结果关联本次播放历史。沿真实求解路径记录应用状态，避免用静态约束列表推断执行结果。[空间查询契约](../../crates/zipzi-contract/src/spatial.rs) · [约束求解](../../crates/zipzi-core/src/skeleton/constraints.rs)

## 通用 Observe 诊断

### 像素归属、遮挡与可见范围

在观察请求中可选地提交图像像素点或半开矩形区域，以及透明度阈值。坐标以左上角为原点，在像素中心取样。查询使用绘制诊断线框、骨架之前的合成帧，复用该帧的纹理采样、绘制顺序、普通及反转遮罩、Offscreen 层级。返回样本序号、实际视图和使用的阈值，使点击位置能映射回同一帧的模型坐标。[GPU 渲染与诊断叠加](../../crates/zipzi-observe/src/gpu.rs) · [合成计划](../../crates/zipzi-render/src/scene.rs)

| 查询结果 | 判读方式 |
| --- | --- |
| 点上的覆盖与遮挡 | 返回最终 RGBA、从前到后的候选对象 ID、通过遮罩后的覆盖值及合成路径。可分别查询阈值以上最前方的对象和该点的各参与层。半透明前景允许背景仍有贡献。 |
| 区域内的可见范围 | 在支持的普通 source-over 合成中，按遮罩和前方图层的透过率计算对象的剩余 alpha 贡献，再按阈值统计输出分辨率下的像素数、包围盒及轮廓。记录总像素数与裁剪范围，完整遮挡返回零面积。 |
| 复杂混合的影响 | 针对读取目标颜色的混合及尚无逐层归因实现的分组，返回支持状态和合成路径。需要衡量视觉影响时，在相同输入上额外渲染一次，仅禁用目标的颜色绘制并保留其遮罩职责，报告最终 RGBA 的变化范围。该测量描述此操作造成的色差，贡献比例字段留空。 |

### 部件隔离与自动取景

为视图增加独立的隔离选择，接受 Mesh 或 Part 及其后代。`topology.targets` 继续选择要画线框的对象。隔离渲染从选中对象沿渲染计划保留所需遮罩源和上层 Offscreen，遮罩源按其在原场景的职责参与计算。结果列出实际选中对象、保留的依赖，以及隔离使用的背景。当外观取决于被排除的背景时，返回背景依赖状态，保留完整场景图供对照。整个过程读取冻结来源。[遮罩与目标依赖](../../crates/zipzi-render/src/scene.rs)

取景与隔离可分别使用。显式 ROI 沿用现有入口。自动取景接受目标、模型单位留白和输出尺寸。固定视野取所有请求帧的目标范围并集，适合编辑前后对照。跟随视野逐帧计算，适合追踪移动部件。默认依据求值几何范围，像素归属就绪后可显式选用可见范围。记录每帧实际 ROI、缩放和偏移。当前选用的范围查询返回空值时，记录原因。例如可见范围模式下，目标可能被完全遮挡。跟随模式可沿用上一次有效视野并标记该帧。首帧没有有效视野时使用调用方指定的备用 ROI，缺省则返回无视野状态。[目标范围查询](../../crates/zipzi-contract/src/spatial.rs) · [ROI 映射](../../crates/zipzi-observe/src/view.rs)

### 变形器控制笼与关键形态追踪

在 `observe` 中按变形器 ID 绘制 Warp 的行列控制网、Rotation 的原点与局部轴。坐标直接取同帧 `EvaluatedDeformer`，投影与网格、骨架一致。在 `samples` 中按 Mesh 和稳定顶点 ID 请求追踪，也可从异常三角形的三个顶点开始。沿实际求值路径记录参与的参数值、绑定 ID、关键形态的采样组合与插值权重，以及经过的 BlendShape、蒙皮、父变形器和 Glue 阶段。将权重标明为关键形态插值权重或骨骼绑定权重。只对所选元素捕获可取得的阶段前后位置，并标记数据缺失的阶段。这样能沿着“袖口翻折 → 异常顶点 → 生效绑定”查回创作数据。[变形器结果](../../crates/zipzi-contract/src/evaluation.rs) · [关键形态选择](../../crates/zipzi-core/src/evaluation/selection.rs) · [网格求值](../../crates/zipzi-core/src/evaluation/meshes.rs)

### 参考图对比与批量展示

客户端接收当前帧和调用方指定的参考帧，可来自不同姿态、正式版本和草稿，或带配准信息的外部参考图。保留双方独立的来源、参数或时间、实际 ROI、分辨率和图层配置。量化差异前核对坐标映射、像素及背景约定。跟随镜头造成的取景变化可通过重渲染到共同 ROI 消除。缺少配准信息时提供并排查看，并说明定量比较所缺的信息。

同视图输出包括并排图、洋葱皮、固定色标的绝对差热图、变化像素数与包围盒。分别报告 alpha 差异和指定展示背景上的颜色差异。允许传入显式区域，分别统计目标区与其余区域，便于发现调整袖口时误动了肩膀。多时间点、多参数姿态可按顺序或参数网格分页拼图，各格标注样本值及视图。需要按对象可见轮廓分区时，使用像素查询产生的区域掩码。[现有图像包读取](../../crates/zipzi-python/client/python/zipzi/docs/recipes.py)

若要量化网格本身的变化，允许显式指定参考样本，并用稳定 Mesh ID、顶点 ID 和三角形连接关系建立对应。拓扑匹配时报告顶点位移与相对参考姿态的面积、翻折、边长变化。拓扑不匹配时报告受影响的 Mesh 及缺失的对应关系。图像比较仍可独立进行。

### 动画与参数区间补采样

在已有 `samples` 上增加有预算的扫描流程。输入一个时间区间或参数扫描路径、几何阈值和样本预算。先检查端点、已知关键位置和区间中点，再对翻折、拉伸、形变突变或图像误差变化明显的区间细分。有图像指标时对候选样本调用 `observe`。每批遵守现有上限，多批固定来源与播放设置，并支持取消。报告实际检查的时间或参数值、触发指标、最坏样本、未细分区间和停止原因。离散采样可能漏掉两点之间的短时异常，因此结论只覆盖实际检查的样本。[采样输入](../../crates/zipzi-contract/src/kernel_tasks.rs) · [质量参考语义](../../crates/zipzi-contract/src/authoring/sampling_quality.rs)

## 协议与交付

1. **先打通 P0。** 在 Contract 定义请求与结果，由 Core 和 Animation 捕获姿态，Runtime 在 CPU 采样结果上投影骨骼记录，Observe 使用同一捕获与 `ViewMapping` 画图。普通请求跳过新增记录的复制、序列化与绘制。通过现有生成器同步 Python 类型、schema 和 API 参考。[采样请求](../../crates/zipzi-contract/src/kernel_tasks.rs) · [观察请求](../../crates/zipzi-contract/src/observation.rs) · [Python 生成流程](../../crates/zipzi-python/README.md)
2. **控制传输量。** 逐骨矩阵和逐顶点 influence 明细通过 CPU 采样的 Job Blob 交付。观察帧包沿用 JSON 头加 PNG，仅补充已启用图层和选择摘要。沿用当前批次数、结果字节与帧头预算。按展开后的选择计费，超限返回现有资源错误。把参与绘制的姿态、权重和图层选项纳入渲染及输入摘要，覆盖“只移动没有挂 Mesh 的骨”也能改变叠加图的情况。[Runtime 帧包与预算](../../crates/zipzi-runtime/src/runtime/tasks.rs) · [渲染摘要](../../crates/zipzi-observe/src/digest.rs) · [输入摘要](../../crates/zipzi-observe/src/gpu.rs)
3. **再交付 P1、P2。** 先完成单骨着色与按顶点读取，再加入距离查询、骨链范围和求解器追踪。各阶段都在冻结的 Published 或 Draft 来源上只读执行，复用 Job 取消和预算释放。项目文件中的骨骼与绑定已足以支持这套设计。
4. **通用诊断按依赖交付。** 基于现有帧包先做几何自动取景、图像比较和多帧展示。控制笼复用同帧变形器数据，逐顶点追踪与 P1 共用稳定顶点选择。隔离渲染和像素查询共用遮罩及 Offscreen 依赖，再接按可见轮廓取景与分区比较。区间扫描先使用 CPU 几何指标，待参考图比较就绪后增加图像指标。
5. **沿用 Job 预算。** 像素探测按点数或区域像素数计费，隔离和色差重渲染计入渲染次数。追踪按选中顶点和实际记录数计费，区间扫描记录总样本数。少量摘要进入结果元数据，大面积掩码和稠密追踪明细使用有界的 Job Blob。结果记录实际诊断选项、算法版本和来源，普通帧包继续使用现有解码方式。

## 已执行的验证

验收模型在 macOS arm64 上运行，Python Connected 连接独立 Runtime 测试宿主。原生 Metal 和 wgpu（Metal）各运行相同的 22 项 Observe 验收，Local 与 Connected 各 11 项，检查 PNG 帧头中的实际后端。Windows D3D11 由 Windows 测试机另行复验，命令与预期结果列于文末。

| 本地验证 | 结果 |
| --- | --- |
| Python SDK | 87 项 Local、Connected、值类型和恢复用例，另有 1 项原生模块发布测试、14 项代码生成测试。 |
| 独立安装的 Python 客户端 | 49 项值类型、Connected 与恢复用例，15 项独立进程连接与发现测试。 |
| Rust Observe | 39 项单元测试、11 项捕获集成测试通过。手动计时用例单独执行。 |
| Rust Runtime | 原生 Metal 通过 3 项观察集成测试、6 项预算与估算测试，wgpu 另通过 3 项观察集成测试。 |
| 静态检查 | Python 严格类型检查无错误或警告。本次变更的 Rust 文件通过格式检查。全仓格式检查仍报告基线已有的差异。 |

在 macOS Metal 上通过 Python Local 和 Connected 两条路径验证了无 Mesh 骨架、镜像与零长度骨、冻结 Draft、IK 混合归零、路径成员切换、骨骼物理开关与重放。权重用例包含同骨多项、零权重、五条影响项、无蒙皮和刚性父骨，并按像素中心的重心坐标核对了 PNG 的 RGBA。

通用诊断用例覆盖半透明层叠加、遮罩源单独保留、反转遮罩、嵌套 Offscreen、加色混合的色差、两种取景方式、控制笼与 Glue 的求值位置、参考比较和分页拼图。区间用例在两个健康端点之间设置一次翻折，核对中点的关键形态插值、异常分数和预算耗尽后的剩余区间。以下矩阵列出数值和图像的预期结果。

### 骨骼、权重与默认捕获成本

Local 与 Connected 均通过带两组动作的蒙皮回放。父骨镜像时核对了子骨根、骨尖和 PNG 投影。分别切换隐藏骨及未激活骨的绘制开关，核对关节的透明度与颜色。超限与取消的顶点追踪 Job 释放后均恢复原预算。在骨骼参数、混合播放、IK 开关和骨骼物理回放中，用最终骨骼仿射基和各自的局部绑定点逐帧重算顶点位置，并与采样几何核对。另测了骨骼参数关键形态、重合零长度骨的稳定拾取、切换 ROI、关闭图层后恢复基线 PNG，以及提交权重观察后取消 Draft 仍得到提交时的绑定结果。

256 骨模型的结构检查覆盖参数和动画捕获。默认请求保留 0 份逐骨姿态，打开骨架后捕获 256 组世界基和局部姿态，两者的求值几何与场景摘要一致。在同一台 macOS arm64 主机，用基线 `4e1acf2c` 和当前代码的 debug 构建交替运行 5 轮，每轮预热 50 次，再计时 500 次。默认参数捕获的 p50 中位数分别为 5.71 和 5.88 微秒，动画为 7.71 和 7.71 微秒。这是单机 CPU 捕获测量，未包含 PNG 编码和 GPU 绘制。复测命令为 `cargo test --locked -p zipzi-observe --lib measure_default_capture_on_256_bones -- --ignored --nocapture`。

### 遮挡、隔离与多帧跟拍

在原生 Metal 的 Local 和 Connected 上，用有透明孔洞的前景逐点核对最终 RGBA、命中对象和完全遮挡的层，区域查询另核对可见像素数与半开扫描线。加色和乘色各通过一次禁用前景的色差验证。带遮罩的移动 Part 用五帧经过“不可见、不可见、原位、移动、消失”，在几何范围和可见轮廓两种取景方式下核对隔离结果、固定视图并集、逐帧视图、备用视图和沿用上一次有效视图。连续缺少目标时，首个有效目标出现之前各帧都报告 `fallback` 或 `empty`。

### 变形来源与参考对比

同一帧内用两个权重各为 0.5 的关键形态驱动顶点，再经过平移的父 Warp 与 Glue，核对三个阶段的 X 坐标依次为 0.25、0.50、0.75。将 CPU 返回的 Warp 控制点投影到 PNG，逐点核对控制笼像素。图像对比使用已知的 6 × 3 矩形，核对变化范围、轮廓内外计数、热图强度和零改动。乱序输入的拼图核对了每格的图像与标签。两次非默认姿态比较验证顶点位移、相对面积、翻折及边长比。另在文档中替换稳定顶点 ID，检查报告列出消失和新增的顶点、三角形。

另测了动画在一侧网格被禁用时的 Glue。该用例中，可见袖口的顶点 X 应为 0.125，旧动画捕获返回 0.625。现在动画捕获保留同一播放姿态，以正常绘制求值校正可见网格和逐顶点 Glue 记录。隐藏侧仍可单独检查。参数采样和回放的可见顶点、Glue 记录一致，另一个顶点的动画 deform 仍正常生效。

图像帧头保留动画的实际时间和已启用的图层设置。比较结果保留双方帧头，缺少视图或 alpha 约定、映射或尺寸不匹配时返回具体配准原因。几何比较同时保留双方的求值参数和回放时间。

### 区间扫描

参数路径和真实动作回放都已在 Local 与 Connected 验证。动作的两个端点均正常，中间一帧的三角形翻折，顶点偏离端点插值 2 个模型单位。CPU 和 GPU 图像指标都定位到中点。提供已知位置时先测端点、已知位置和全区间中点，再给每个起始区段一次检查机会，随后按异常程度细分。返回的 `intervals` 连续覆盖整个输入区间，逐段说明停止原因。`samples` 是实际采样点，`unresolved` 给出受预算或取消影响的待查区间。达到最小步长、预算不足以访问所有已知点、数值与图像任务之间取消均有回归用例。

## 验收

下列场景均已在本地验证。CPU 数值、资源计数和捕获成本取自对应的 Rust 或 Python 入口，图像用例在两种 macOS 渲染路径上复验。

| 阶段与场景 | 通过条件 |
| --- | --- |
| P0　空场景与无 Mesh 双骨链 | 空场景返回空数组。创建双骨后查询得到父子 ID。开启骨架时 PNG 中可见两骨，关闭时恢复基线图像。 |
| P0　弯肘与 ROI | 用上臂长 2、前臂长 1 的测试模型，将前臂在肘部旋转 90°。上臂从原点沿 +X 时，预期肘在 `(2, 0)`、腕在 `(2, 1)`。数值结果与预期相符，投影点落在关节像素内。改变 ROI 和输出宽高比后复查。 |
| P0　播放、约束与边界 | 覆盖骨骼参数关键形态、动作混合、IK、启用骨骼物理的重放。逐帧对照同次求值的蒙皮几何。另测镜像父级、零长度骨、显示隐藏和 Skin 未激活四种情况。 |
| P0/P1　来源与成本 | Draft 中改变骨长或绑定后提交观察，再推进或取消 Draft。已提交 Job 对应原来源。分别检查取消和超限后的预算释放，以及默认请求的输出和捕获开销。 |
| P1　袖口多重绑定 | 同一顶点给前臂两条权重 0.15、0.25 的 influence，保留不同 ID 与绑定点。顶点明细返回两项，热图顶点值为 0.40。将同一套数据通过 Local 和 Connected 读取，核对帧头的原始权重范围、正权重顶点数和当前姿态坐标。刚性绑定、零权重和未蒙皮模型分别覆盖。 |
| P2　命中与追踪 | 重叠和零长度骨命中顺序可重复。对 IK 开关、路径成员切换和混合通道归零逐帧核对追踪记录。 |
| 像素归属与面积 | 用有透明孔洞的前景覆盖纯色背景。孔内命中背景，孔外遮挡关系正确。将前景改为半透明后两层均返回。再测反转遮罩、嵌套 Offscreen 和读取目标颜色的混合模式，分别核对可见面积、支持状态与重渲染色差。 |
| 部件隔离与跟拍 | 将移动袖口置于有遮罩的 Part，旁边放一件无关部件。隔离图只显示袖口和正确的裁切边缘。固定视野各帧映射一致，跟随视野把袖口纳入画面，目标消失的帧有明确状态。 |
| 控制笼与形变来源 | 以两关键形态插值驱动一个顶点，再叠加父 Warp 和 Glue。在中点采样，核对关键形态的采样组合与权重、Warp 控制点投影、最终顶点位置，以及追踪列出的各阶段。 |
| 参考图比较与拼图 | 在相同视图中人为改动一个已知矩形，检查差异像素数、包围盒、目标内外指标和热图。零改动得到空差异。打乱输入时间后按标签核对拼图，视图不兼容时返回配准状态。 |
| 参考姿态与拓扑 | 对同一三角形指定两个非默认姿态，核对已知位移与边长变化。在参考版本中换掉一个顶点 ID 后，报告该 Mesh 无法逐顶点对应。 |
| 区间扫描 | 构造端点正常、中点翻折的动作和参数路径，要求输出异常位置及触发指标。另用紧预算覆盖提前停止，报告能指出实际采样点和未检查的区间。 |

数值部分以 Core 的骨骼集成用例和 Runtime 采样为起点。图像部分扩充 Runtime 的 `observation` 目标与 Python 的 `--observation` 门禁，在 Local 和 Connected 两种宿主路径对照数值、视图映射和 PNG。[现有骨骼用例](../../crates/zipzi-core/tests/skeletal_rig.rs) · [Runtime 观察用例](../../crates/zipzi-runtime/tests/observation.rs) · [Python 观察用例](../../crates/zipzi-python/tests/observation_cases.py)

## Windows 原生 D3D11 复验

由 Windows 测试机执行。在仓库根目录运行以下 PowerShell 命令，使用支持 D3D11 的硬件适配器、MSVC 工具链及仓库约定的 Rust、uv 和 CPython。

```powershell
uv sync --locked
uv run --locked python tools/dev.py test sdk python --observation
cargo test --locked -p zipzi-runtime --features gpu-observation --test observation --test observation_estimates -- --include-ignored
```

| 验证项目 | 预期结果 |
| --- | --- |
| 宿主与后端 | Python 共 22 项，Local 和 Connected 各 11 项，全部通过且无跳过。两条路径的帧头均返回 `adapter_backend = D3D11` 及非空适配器名称。 |
| 骨骼与蒙皮 | 弯肘的腕点在模型坐标 (2, 1)，改变视野后与 PNG 关节对齐。镜像、零长度、隐藏和未激活骨可区分。两条同骨绑定的明细独立，热图权重为 0.40。 |
| 遮挡、隔离与取景 | 透明孔洞命中背景，完全遮挡的层可见面积为 0。普通遮罩、反转遮罩和嵌套 Offscreen 保留依赖。移动袖口的固定镜头一致，消失后跟拍沿用上次有效视图。 |
| 形变、图像与扫描 | Warp 控制点投影与控制笼像素一致，Glue 与最终顶点同帧。6 × 3 矩形报告 18 个变化像素。参数路径和动画均能定位中点翻折，预算或取消后列出待查区间。 |
| Runtime 资源与来源 | 两个 Rust 集成目标分别通过 3 项和 6 项。正式版本和 Draft 冻结后读取原内容，取消、超限及释放结果后恢复预算。 |
