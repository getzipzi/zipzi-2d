# Motion 轨道存储与编辑重构

已实施。原设计以 `f6a338284` 为起点。下文的旧结构和问题描述用于说明设计背景。最终接口见 [Python SDK 指南](../../../crates/zipzi-python/client/python/zipzi/docs/guide.md#write-direct-tracks)，实测数据见[重构前后对比](#重构前后对比)。

## 实际落地

- 未发布的 v53 只使用新布局。数值轨的首键、区间和采样器放在 `FunctionDef::Curve`。按执行顺序保存 `MotionSource.tracks` 和 `MotionClip.tracks`。显示顺序单独管理。旧版本的显式顺序可能只列普通曲线，读取时按原有相对位置补齐其余轨。
- 读写边界使用 [TrackData](../../../crates/zipzi-contract/src/document/track_data.rs)。`MotionClipView` 是按需的类型化视图，供播放、导出和点编辑算法使用。骨骼、Slot 和约束保留 Spine 的采样语义。SDK 不再暴露两份轨道集合。
- [MotionTrackDraft](../../../crates/zipzi-core/src/state/motion_curves.rs) 按轨修改调用和定义，未选中的记录保留原引用。验证和锁检查仍使用类型化视图。点编辑走 [CurveWorkspace](../../../crates/zipzi-sdk/src/motion_curve.rs)，共享或锁可能影响中间结果时保留命令边界。
- [整轨准入检查](../../../crates/zipzi-sdk/src/motion_curve/admission.rs)按键 ID 和相邻端点识别改动。创建动作、更新动作和写入整轨与点编辑共用值域、时间和插值规则。完整重建 motion3 时保留显式源时间范围，后续写键使用播放时长。参数值域随当前动作的混合模式确定，Python `Edit.set_key` 在应用草稿时检查参数值域。
- 底层编辑命令为 `CommandMotionTracks`，共享策略作用于整条命令。创建、替换和删除使用 `TrackChange`，局部编辑和跨轨同时移动放入 `TrackChangePatch`。共享参数曲线支持联动、分离或拒绝，默认拒绝。嵌套调用应定位到源动作。高层 `Edit` 只在单条轨道命令超过请求预算时按完整变更拆分。普通混合命令保留原有批次语义。
- 共享判断包括草稿中的非直属调用。多个调用共用一个定义时可独立化。若同一调用的输出还被其他导出、参数或权重引用，单独复制定义无法隔离影响，独立编辑返回 `SHARED_FUNCTION_SOURCE`。[跨端回归](../../../crates/zipzi-python/tests/motion_track_cases.py)覆盖这两种情况，以及目标锁、导入区间、值域和批处理失败回滚。

## 决策

**本轮从底层存储开始统一。** v53 尚未发布，直接修改 v53 的 Function 图契约，保留版本号 53。同步改动内存中的 `MotionSource`、编辑投影 `MotionClip`、SDK 和 Editor。分支只读写一种当前布局，旧开发版 v53 没有兼容读法或迁移步骤。

| 层次 | 现状 | 本轮目标 |
| --- | --- | --- |
| v53 数值定义 | `FunctionDef::Curve` 和 `Timeline::Scalar` | 一种 `FunctionDef::Curve`，显式保存 `sampling` |
| 动作内存结构 | `MotionSource.curves` 和 `skeletal.timelines` | 一份有序的 `MotionSource.tracks`，按定义 ID 共享 |
| 编辑与 SDK | `MotionClip.tracks` 和 `skeletal.channels` | 一份 `MotionClip.tracks`，所有轨道按 ID 读写、批量提交和撤销 |
| 播放 | 两类曲线的采样结果可能不同 | 保留各自的采样器，由相同结构编译出播放数据 |

仅在编辑层适配会让每次读写继续拆装两套键和轨道，也让上层接口依赖即将删除的结构。统一存储后，参数、骨骼、Slot 颜色和约束共用键与区间算法。附件、排序、变形等进入同一集合，保留表达隐藏、稀疏顶点和跨时刻触发所需的键类型。

第一条验收路径是同一个动作里同时编辑参数、骨骼旋转和 Slot Alpha。三者都能查找、写键、删除和撤销。前两者可以在允许的区间上调整手柄。对 Slot Alpha 提交手柄时，整笔编辑失败并指出受限的区间。增加一种数值目标时，Runtime 和 Python 的批处理逻辑无需随之改动。

### 重构前的分支如何影响上层

| 现象 | 根因 | 改动位置 |
| --- | --- | --- |
| 参数和骨骼都能输出一个数，却要用两套路径处理首键、终点和共享 | [保存](../../../crates/zipzi-core/src/state/function_data/collect.rs)先写曲线再写时间序列，[读取](../../../crates/zipzi-core/src/state/function_data/restore.rs)用 `curve_properties` 分流，还要求普通曲线排在时间序列之前 | 将 `Timeline::Scalar` 并入 `Curve`，按图中顺序恢复直属轨道 |
| 同一个骨轨 ID 能在时间轴查到，也能参与混合移动键，却会被 `MotionEditDeleteTracks` 报为 `MISSING_MOTION_TRACK` | [只读视图](../../../crates/zipzi-contract/src/document/motion_tracks.rs)覆盖全部轨道，[编辑索引和删除](../../../crates/zipzi-core/src/model_validation/motion_authoring.rs)只处理 `clip.tracks` | 统一寻址、权限判断和写回 |
| 同属 `ScalarTrack` 的骨骼和 Slot 颜色写入速度差异大 | [Python 构造器](../../../crates/zipzi-python/client/python/zipzi/animation/_edit.py)把两者展开为逐键命令。[Runtime](../../../crates/zipzi-runtime/src/runtime/wire.rs)只对相邻的同动作同类写骨键或手柄归组。[SDK](../../../crates/zipzi-sdk/src/authoring/commands/motions.rs)对符合条件的组共用工作区，其余仍可能逐项替换和校验动作 | 让 SDK 按编辑依赖安排工作区，移除 Runtime 对通道的识别 |
| 查询键后不能原样写回整条曲线 | [QueryMotionKeys](../../../crates/zipzi-runtime/src/query/motion.rs)只返回数值键的 ID、时间和值。[Track.keys](../../../crates/zipzi-python/client/python/zipzi/animation/_model.py)另有一份类型表，尚缺 Warp | 由同一份带类型的轨道契约生成读写接口，保留轻量键查询 |

一次 `draft.apply(*commands)` 已能减少跨进程调用，但内部仍可能进行多次动作编辑。只合并 Rust 结构体无法消除这部分成本。只增加按骨轨写入的命令也会留下查找、权限和其他通道的问题。

## 数据模型

### 数值曲线只存一种

[当前 Function 定义](../../../crates/zipzi-contract/src/function.rs)中，普通曲线将 ID 放在 `MotionKey` 上，[标量时间序列](../../../crates/zipzi-contract/src/function/timeline.rs)把 ID 分散到 `initial_key_id` 和 `segment.key_id`。两者都描述首键和从前键出发的区间。直接扩展前者，删除 `Timeline::Scalar`，把采样方式作为每个数值定义的必填字段。

```text
FunctionDef::Curve {
    input_id, output_id, signature?,
    sampling: Standard | Spine,
    initial: MotionKey { id, time, value },
    segments: [MotionSegment { end: MotionKey, curve: MotionCurve, frame_step }]
}

MotionCurve = Linear | Stepped | InverseStepped | AutoSmooth
            | Bezier { control1, control2, preset? }
            | Sampled { interior, stepped }
```

| 字段或行为 | Standard | Spine |
| --- | --- | --- |
| 首键前 | 沿用普通曲线的区间规则 | 无贡献，保留已有姿势 |
| 端点时间 | 严格递增 | 允许已有同刻键，保留原序 |
| 插值数据 | 线性、阶跃、反向阶跃、自动平滑、手动 Bézier 和预设 | 线性、阶跃、原始 Bézier 手柄或有序折线 |
| 时间域 | 动作调用提供 FPS 与受限模式。独立函数可有自己的签名 | 使用局部秒。Frame Step 为 Off，禁止预设 |
| 求值准备 | 按时间域编译普通曲线 | 按原有精度预展开控制点或保留有序样本 |

同一份 [MotionSegment](../../../crates/zipzi-contract/src/document/motion.rs) 同时服务存储、键编辑和整轨查询。区间设置属于前键出发的区间，手柄通过终点键 ID 和左右标记定位。控制点与内部样本没有键 ID。定义只保存原始手柄或原始采样，九个派生点只在求值时生成。导入时有控制点就写 `Bezier`，有内部点就写 `Sampled` 并保留原有阶跃位，两者都没有则写 `Linear` 或 `Stepped`。沿用[现有限制](../../../crates/zipzi-core/src/skeleton/animation.rs)，拒绝控制点与内部点或阶跃并存。普通曲线禁止 `Sampled`。所有写入和读档共用这些校验。

同一目标可以由独立函数或嵌套调用驱动。禁止从目标类型、定义 ID 前缀或手柄形状推断 `sampling`。保留曲线端口和可选 `CurveSignature`，独立映射按签名解释输入坐标和输出单位。沿 [Function 的导出路径](../../../crates/zipzi-core/src/function/schedule.rs)解析骨骼等通道的单位，拒绝不兼容的多处使用。直接建轨使用各目标现有的默认采样和准入规则。换绑定不能隐式改变采样。

### 每个动作只有一份直属轨道集合

[原生文档](../../../crates/zipzi-project/src/codec/functions.rs)继续保存 Function 图、目录、实例和动作属性。一个定义可以有多个调用，多个注册项可以指向同一实例。保留这层关系可以避免保存整轨数组时复制共享内容。

```text
FunctionGraph.functions[function_id]       → Curve 或非数值 Timeline
Composite.calls → Composite.outputs        → Instance.applications
MotionProperties.track_properties[track_id] → key_aliases, fade_in/out, extensions

MotionSource
  tracks: SharedVec<Arc<TrackUse>>        按直属调用的相对执行顺序
  skeletal_binding: Option<String>         包括具名空绑定
  event_stream, track_order, time, driver, ...

TrackUse = { call, application, definition, properties }
definition = Arc<Curve> | Arc<Timeline>    仅限可作轨道的定义
MotionClip.tracks = [TrackData { id, binding, content, properties }]
content = Numeric { sampling, initial, segments }
        | Attachment(...) | DrawOrder(...) | PhysicsReset(...) | Sequence(...)
        | Warp(...) | MeshDeform(...) | SourceDeform(...)
```

- **定义**。图中每个 `function_id` 只存一次键数据。内存中按 ID 解析并复用定义引用。内容相同、ID 不同的定义保持独立。保留目录、未使用的定义、私有表情场景及其 ID 作用域。现有曲线链接、独立化和锁传播范围保持不变。统一存储不会自动开放新的链接能力。
- **使用**。用一份 `TrackUse` 取代 [MotionCurveUse](../../../crates/zipzi-core/src/state/motion_curves.rs) 与 [TimelineUse](../../../crates/zipzi-core/src/state/motion_timelines.rs) 的轨道分支。轨道 ID 取直属 `Application.id`，与相应调用和导出的 ID 一致。每条直属轨在 `track_properties` 中恰有一项，属性为空也保留 `{}`。该表取代 `curve_properties`，标记直属关系，保存调用局部的别名、淡化和扩展。键、目标、执行顺序都只存在图中。对不支持别名或淡化的轨种拒绝非法属性。
- **绑定**。目标与权重归 `Application`。[Target](../../../crates/zipzi-contract/src/function/property.rs) 的 `PropertyKey` 标识目标，`Contribution` 表示绝对值、偏移、因子或选择。保留未解析的外部标识、Model 效果和未指定目标。原来用映射键表示的 Mesh、Warp、附件或约束 ID 归入目标。按属性查找返回匹配集合，普通轨允许重复目标，骨骼体系仍校验目标与通道唯一。
- **投影**。[MotionSource](../../../crates/zipzi-core/src/state/motion_source.rs) 去掉 `curves` 和 `skeletal.timelines` 两个容器。`MotionClip` 的 `tracks` 覆盖所有直属轨，移除 `skeletal.channels`，具名绑定移到动作级字段。编辑时借用同一份定义，用局部键 ID 访问。只在查询或命令边界物化 `TrackData`。索引和预绑定采样表可缓存，均可从定义重建。文件不另存缓存或 `MotionClip.tracks`。
- **其他值类型**。保留 `Timeline` 的附件、排序、物理重置、Warp、原生和来源空间变形等载荷，保留空轨、显式隐藏、稀疏覆盖和触发语义。Sequence 仅保留已有能力。事件仍是动作的独立事件流。变形键内部无轨道身份的插值进度和以参数为轴的 `StepTrack` 不增加动作轨道身份。

### 图与轨道之间如何读写

1. [读取根节点](../../../crates/zipzi-core/src/state/function_data/restore.rs)时，按 `track_properties` 的成员资格及 `Call → Export → Application` 关系识别直属轨。校验每项只被消费一次，端口、目标、局部键映射和绑定都匹配。事件单独识别。其他调用由 [FunctionWiring](../../../crates/zipzi-core/src/state/function_data/wiring.rs) 保留原位置，包含时间重映射和嵌套调用。缺失引用、重复 ID、悬空元数据、无合法归属的直属定义和冲突路由在发布前拒绝。
2. [保存](../../../crates/zipzi-core/src/state/function_data/collect.rs)时顺序遍历 `tracks` 一次，按定义 ID 写入叶节点，写出调用、导出、应用及局部属性，再按原位置合回其他调用。取消「普通曲线必须排在时间序列之前」的读写限制。图的应用顺序、各求值阶段及各类贡献的执行次序保持原语义。UI 的 `track_order` 只用于显示，空值沿用默认排序，非空时为直属轨 ID 的完整排列。历史文件中只覆盖普通轨的显式顺序按原显示位置补齐其余轨道。
3. 编辑按文档版本或 Draft 序号及 `(clip_id, track_id)` 定位，再用 `MotionKeyRef` 解析调用局部键。共享写入前将本地键映射回定义键。首次修改时可浅复制[轨道引用数组](../../../crates/zipzi-contract/src/shared_vec.rs)，仅对受影响的定义和使用记录做写时复制。校验通过后统一安装候选。增量编译依据定义内容、采样方式和调用时间域判断复用，修改绑定、时钟或共享边时重新检查受影响的路由。
4. [预览编译](../../../crates/zipzi-core/src/function/program.rs)、[游戏编译](../../../crates/zipzi-eval/src/function.rs)和[骨骼预绑定](../../../crates/zipzi-eval/src/model/scalars.rs)从同一数值定义生成各自需要的播放数据。保留现有播放算子和导出边界，编译时显式选择采样器。游戏包和外部格式的兼容要求独立于未发布的原生 v53。

例如 [Blink 样例](../../../fixtures/function/calls/README.md)有 EyeOpen 和 Lid 旋转两条直属轨。新布局中两条定义都是 `curve`，前者为 `standard`，后者为 `spine`。Happy 与 Idle 通过各自的时间映射调用 Blink。修改 Lid 仍只编辑一份源数据，父动作不会多出 Lid 轨或重复触发事件。

### 把采样和编辑能力分开

[普通曲线](../../../crates/zipzi-eval/src/motion.rs)和 [Spine 标量](../../../crates/zipzi-eval/src/curve.rs)有不同的求值约定。以 (0, 0) 到 (1, 1) 的曲线为例，两只手柄均取 (1/3, 0) 和 (2/3, 1)。

| 时间 | 非受限普通 Bézier | Spine Bézier |
| ---: | ---: | ---: |
| 0.25 | 0.15625 | 0.16 |
| 0.50 | 0.5 | 0.5 |
| 0.75 | 0.84375 | 0.84 |

[回归测试](../../../crates/zipzi-eval/tests/curve_semantics.rs)直接调用两套求值器。只比较端点和中点会漏掉这个差异。重构时保留以下约定。

- 普通轨保留受限与非受限的 Bézier 时间映射、反向阶跃、Auto Smooth 分组、预设和 Frame Step。保形插键仍走原有细分与精度判断。
- 骨骼体系首键前不覆盖已有姿势。导入的同刻键以原序取最后值，改时拒绝新增碰撞。Spine 手柄按参数生成九个内部点，依次在折线上插值。保形插键沿原折线切分，不能重排回折点、丢弃原采样或重新拟合两段手柄。Slot 颜色还要保留钳制边界。
- 把[区间能力的等级比较](../../../crates/zipzi-sdk/src/motion_curve/intervals.rs)改为按操作判断。查询、SDK 写入和 Editor 共用一次规则定义。先看目标和区间支持哪些操作，再看锁、共享关系和当前数据能否安全执行。允许读取导入的控制点不代表允许改写它们。Slot 颜色能写键，手动插值保持只读。离散约束仅阶跃，连续约束支持线性与阶跃，符合精度与时间条件的骨轨可手动调整 Bézier。

## 文件兼容与样例

[原生文件入口](../../../crates/zipzi-project/src/codec/state_decode.rs)继续以文档版本分流。沿用 ZIP 容器、资源、纹理原点和原子保存流程。唯一写出格式是修改后的 v53。

| 输入 | 读写约定 |
| --- | --- |
| 已发布的 v22、v23、v24 | 在 [v22](../../../crates/zipzi-project/src/codec/v22.rs) 和 [旧动作解码](../../../crates/zipzi-project/src/codec/legacy_motion.rs) 中固定历史字段。v22 当前直接反序列化为 `MotionClip` 的部分要改成文件边界专用结构。按历史规则解析后一次构造新轨道 |
| 已发布的 v47、v48 | [扁平轨道解码](../../../crates/zipzi-project/src/codec/motion_tracks.rs)当前复用 `ScalarTrack` 等内部类型。将旧字段限制在解码器内，直接组合键 ID、端点与区间，保留映射目标、显示顺序、空绑定和私有表情轨。历史写入器仅用于测试 |
| 本分支的当前 v53 | 只接受新结构。曲线必须有 `sampling`，动作属性必须有 `track_properties`。移除 `Timeline::Scalar` 和 `curve_properties`。新旧字段并存或缺少必填字段均拒绝。只保留一套编解码和文档 |
| 修改前的开发版 v53 及其他未发布布局 | 不承诺打开。没有旧布局探测、缺省推断、双写、兼容别名或迁移器。无需升级到 v54 |

读历史工程时原文件保持不变。保存后检查当前图，再重开、重存、重开一次。比对轨道与键 ID、局部别名、执行与显示顺序、原始采样、事件、空绑定、扩展和资源。保持 [motion3 内容指纹](../../../crates/zipzi-project/src/motion.rs)的历史字段及顺序，验证未编辑的未知扩展仍能导出，编辑后的限制仍生效。同步更新 [FORMAT.md](../../../crates/zipzi-project/FORMAT.md)、解码[内存预算](../../../crates/zipzi-project/src/archive/decode_workspace.rs)和[常驻数据计费](../../../crates/zipzi-core/src/state/cost.rs)。共享定义按实际持有量计费，检查密集手柄与大折线的峰值。

### 现有样例覆盖了什么

在 `f6a338284` 上只读检查了 [fixtures/function](../../../fixtures/function/) 中全部 18 份 v53 工程。在内存里按提案调整 JSON 形状并重新解析，核对定义 ID 集合、调用、导出、应用、数值键 ID 和坐标、别名引用及直属轨相对次序。按文件分别计数，同源样例有重复。

- 27 条普通直属轨和 14 条骨骼体系直属数值轨可以共用一套布局。动作根节点另有 18 个曲线调用不属于直属轨。仅凭 `kind = curve` 构造时间轴会误收这些调用。
- 14 个标量定义只有 13 段，均不带原始手柄或内部样本。还要增加混合顺序、Spine 控制点、回折折线、阶跃附带内部点、同刻键、空轨和多种非数值轨的当前格式样例。结构试验未运行新 Rust 编解码器。
- 实施时在同一变更中重建受影响的 v53 测试工程，核对全部 18 份。更新结构断言，保留原有行为断言和独立播放参考值。已发布版本的样例保持原样。

## 两条写入路径，共用编辑内核

### 新动作

`MotionBuilder` 在本地按调用顺序收集完整轨道。保留现有 `parameter()`、`bone()` 和 `slot_color()` 作为易用入口。三者都构造 `TrackData`，一次 `CommandCreateMotion` 提交整个 `MotionClip.tracks`。时钟换算、默认插值、预留 ID、重复目标检查、约束取值和骨骼绑定必须与逐键路径等价。涉及已有数据的局部操作，例如修改单个绘制成员而保留同帧其他成员，仍按操作语义执行。

候选动作交给 Rust 做最终校验。单纯绕开逐键命令可能跳过写键时的限制，因此要用同一套准入规则验证新建与修改，覆盖错误输入。高层 `Edit.apply` 目前返回底层命令结果，命令压缩会改变结果数量。Python 文档、类型、用例和使用结果数量的调用方需一并更新。已提交的底层命令仍各自得到一个结果。

### 已有动作

保留 `Track.keys` 轻量读取。新增一个完整轨道查询和一个按动作提交的编辑入口。下列名称仅用于说明语义。

```text
QueryMotionTrackData(clip, tracks, cursor) → versioned TrackData pages
MotionEditTracks(clip, changes)            → one atomic edit

Change = Create(TrackData)
       | ReplaceContent(track_id, content, sharing)
       | Delete(track_id)
       | Patch(track_id, operations, sharing)
       | MoveKeys(moves, sharing)
```

- 同一版本读取多轨，返回可写回的原始区间设置。大轨道按区间分页，每页带起点 ID 和连续游标，组装时只保留一次边界键。版本或 Draft 序号变化就拒绝拼接。重放时沿用同一份来源检查，避免旧数据覆盖新编辑。
- Create 要求新 ID，ReplaceContent 和 Delete 要求轨道已存在。替换内容保留轨道 ID、绑定、端口、签名和采样方式，拒绝隐式转换曲线类型。保留键沿用原 ID，新键显式分配 ID。删除旧键、改变邻接区间、修改手柄都要检查锁。未知扩展沿用现有的编辑限制。可编辑动作中的只读段允许原样保留，改动受保护内容则拒绝。删除最后一个键沿用该轨道种类的空轨规则，例如删除骨轨的最后一个键时移除轨道、保留具名骨骼绑定。
- Patch 复用既有的插键、移动、删键和区间操作。同一动作内跨轨同时移动仍保留为一组 `MoveKeys`，避免顺序执行产生临时碰撞。仅修改两个控制点时可以只传两个点。重算 60 条完整曲线时按轨传终点和区间，省掉再发插值命令和逐个改手柄。
- 共享曲线默认拒绝有歧义的修改。明确选择联动时经本地键映射检查所有受影响调用及其锁，选择独立时先分离一次再写。解除一条绑定与删除共享定义分别处理。嵌套实例的局部时间和定义时间不能混用。首版无法无歧义写回的路径返回明确错误。
- 新增或替换的内容只触及选定轨道。禁止拿旧快照组装 `CommandPutMotion` 回写整个动作。批量接口沿用请求字节、内存和取消限制，另按总键数、采样点和变形数据核算工作量。超出一条请求时按轨切分，在同一 Draft 发布。单轨超限须明确报错，不能写半条轨道。

Python 使用方只需要知道想改哪个轨道和哪些区间。以下是已有动作的目标用法，示意两个操作共用一笔撤销。为了突出局部修改，此处直接沿用调用方读到的稳定键 ID。

```python
edit = model.edit()
for track in (parameter_track, rotation_track):
    edit.set_handles(track, end_key_id=end_keys[track.id], controls=points[track.id])
edit.set_key(alpha_key, value=0.7)
with session.draft("Adjust timing", expected=model.version) as draft:
    edit.apply(draft)
```

`Edit.set_key` 支持参数、骨骼、Slot 颜色和约束。将 [_direct 和键查询](../../../crates/zipzi-python/client/python/zipzi/animation/_edit.py) 按来源版本与轨道复用，避免每改一个点重新查询依赖和整条轨道。高层保留帧输入和通道单位，底层以动作局部秒和 f32 写入。创建与查询都从同一契约生成类型，避免 Python 再手写一份变体表。

### 工作区如何处理一批操作

1. Runtime 做协议、容量、取消和结果对应检查，将相邻同动作编辑按原顺序交给 SDK。把当前识别 `WriteBoneKey` 与 `BezierHandle` 的逻辑移出 Runtime。不同动作、关系变更和其他依赖前序结果的命令构成边界。禁止为合批跨过这些边界重排。
2. SDK 将 [CurveWorkspace](../../../crates/zipzi-sdk/src/motion_curve.rs) 的候选改为基于 `MotionSource.tracks` 的写时复制视图。索引将轨道 ID 定位至使用记录，将本地键 ID 定位至定义内的键。结构性增删后更新受影响的索引。读取、改时、剪贴板和删除共用同一寻址规则。区分轨道不存在、操作不支持、被锁定、共享冲突和版本过期。
3. 每步按当前候选检查 ID、目标、时间、范围、锁和区间。影响邻段或 Auto Smooth 组时扩大检查范围。已有命令只有在能保留逐条失败顺序和中间约束时才合批。其他操作在边界完成校验。新整轨替换以完整输入为原子单位，失败报告变更序号、轨道和键。
4. 每个安全批次只做一次候选动作的完整校验和一次写回。改造 Builder 现有的 `replace_authored_motion` 路径，直接接收候选使用记录与变更定义，省去整份 `MotionClip` 的投影和反向转换。继续由 Builder 处理共享传播、历史和失效通知。输入校验和候选校验分别计数。保留 Draft 的原子失败和取消行为。成功发布一次，Undo 和 Redo 各一步。

## 设计阶段的初测

在仓库根目录运行 [Python 基准](../../../tools/benchmarks/motion-track-authoring.py)。

```sh
./tools/dev-python tools/benchmarks/motion-track-authoring.py
```

Python Local，dev 构建，30 fps，0 到 120 帧每 3 帧一个键，共 41 键。预建 60 个参数、60 根骨骼和 60 个 Slot，每个用例用单轨预热，取三次中位数。前三项分别用高层 API 新建参数、骨骼旋转和 Slot Alpha。最后一项在已有骨轨上每轨一次 `apply`，含一条设置插值的命令和 80 条手柄命令，全部在同一个 Draft。各项分别计时，不相加当作同一次请求。

| 轨数 | 用例 | 命令数 | Python 构造 ms | 提交及发布 ms | 用读回的完整动作重新创建 ms |
| ---: | --- | ---: | ---: | ---: | ---: |
| 15 | 参数 | 1 | 4.84 | 8.59 | 9.87 |
| 15 | 骨骼旋转 | 616 | 4.00 | 21.63 | 7.06 |
| 15 | Slot Alpha | 616 | 4.37 | 876.29 | 8.67 |
| 15 | 已有骨轨手柄 | 1,215 | 7.45 | 27.69 | 11.21 |
| 60 | 参数 | 1 | 17.49 | 34.21 | 30.86 |
| 60 | 骨骼旋转 | 2,461 | 21.86 | 213.80 | 33.62 |
| 60 | Slot Alpha | 2,461 | 37.56 | 35,089.73 | 55.97 |
| 60 | 已有骨轨手柄 | 4,860 | 60.39 | 241.55 | 69.92 |

提交及发布含打开 Draft、`apply` 和发布。读回、验证和 Undo 单独执行。最后一列在撤销后通过现有 `CommandCreateMotion` 重建同一动作，已排除取得完整动作的成本。脚本逐项验证键值、时间、控制点和重建后的全动作相等，也检查撤销手柄修改能恢复原动作。

**解读限制**。完整基准期间主机有其他计算负载。较早单测新建路径时，同规模 60 轨提交及发布的中位数分别为参数 26.98 ms、骨骼 99.51 ms、Slot 颜色 9,980.91 ms。两轮都可见相同命令数和相同标量存储下的显著差距。表中均为设计阶段的原实现，重建对照仅说明完整数据能一次写入。不能据此承诺局部替换的加速比，也不能直接对照不同环境下逐句柄往返的 40 至 60 秒。

## 实施与验收顺序

先冻结现有采样与播放参考值、图关系、历史文件样例和 Python 基准。下表按依赖排序，第 1、2 步连同直接调用方与当前格式样例一起切换。分步开发期间也只保留一个当前文件格式。

| 步骤 | 交付 | 验收 |
| --- | --- | --- |
| 1. 数值定义和 v53 | 修改 Contract、Function 图、编解码、历史读入、内存计费与播放编译。同步处理独立函数、表情源和 Slider | 参数和骨骼都写为 `curve`。文件中没有 `timeline.scalar`、`curve_properties` 或重复的轨道键数组。混合新旧字段、非法采样组合、错误别名及单位冲突均被拒绝。历史工程和当前工程通过两轮保存重开 |
| 2. 统一轨道集合 | 替换 `MotionSource`、`MotionClip` 和轨道索引，更新导入导出、Editor、SDK、Python 生成物和基准脚本。删除被取代的内部类型 | 直属与嵌套调用交错、同目标多轨、共享与私有定义、空绑定和最后一键均保持语义。所有轨种按 ID 读写命中同一对象。Warp 查询可解码，显示重排不影响采样和执行顺序 |
| 3. 统一工作区 | 下沉命令分组与按操作判断能力。以参数、骨骼、Slot 颜色和约束混合写入验收 | 比较逐条与批量的文档、结果顺序、首个错误、锁、版本和历史。注入失败与取消，验证零发布。可合并的单动作批次只建一次工作区、完整校验一次候选、写回一次。未改定义继续共享 |
| 4. 整轨读写与复测 | 实现完整查询、批量编辑和 Python 高层构造器，更新 SDK 示例 | 60 轨新建压成一个创建命令。已有动作只换选中轨，保持共享别名和扩展。验证分页、过期版本、超限和跨调用回滚。分别测存储切换后、批处理后与基线的差异，区分 Local 与 Connected，记录请求数、字节数、构造、提交及峰值内存 |

各阶段都比较帧间采样、共享编辑和外部格式往返。保留 motion3 扩展与烘焙行为、Spine 的原始控制点与采样折线。原生工程覆盖 v22、v23、v24、v47、v48 和当前版本，验证打开、以当前格式保存、重开。不要把已停止的[骨骼 Auto Smooth 计划](../../plans/bone-auto-smooth.md)混入本轮重构。

```sh
cargo test --locked -p zipzi-eval --test curve_semantics
cargo test --locked -p zipzi-sdk --test authoring -- spine_fk::bone_bezier_authoring spine_fk::scale_time_preserves_imported_ties spine_fk::changing_imported_bone_interpolation spine_fk::sampled_slot_keys spine_fk::samples_setup_offsets spine_fk::deleting_the_last_bone_key
cargo test --locked -p zipzi-project --test function_native --test native_compatibility --test function_playback
```

改动契约或生产代码后，另跑 `cargo test --locked -p zipzi-contract`、`uv run --locked python tools/test_tools.py -p test_python_codegen.py`、`./tools/test-sdk.sh python` 和 `./tools/test-sdk.sh python-connected`，并补齐实际受影响的 Editor 交互和导出测试。

## 重构前后对比

基线使用 `708f461b0`，已加入采样回归和 Connected 基准，尚未切换存储。为基线脚本补了相同的命令字节数和进程峰值统计。新旧版本使用同机 dev 构建、独立会话，预热后各取三次中位数。计时包含打开 Draft、提交和发布。每条轨道有 41 个键，调整手柄的场景每轨有 40 段。逐手柄场景每轨一次提交，替换场景一次提交所有轨。读取、校验、Undo 和重建对照均在计时之外。

| 轨数 | 操作 | 命令数 | apply 次数 | 命令 JSON 字节 | Local ms | 加速 | Connected ms | 加速 |
| ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 60 | 新建参数 | 1 | 1 | 399590 → 404278 | 24.34 → 25.69 | 0.95× | 50.46 → 51.84 | 0.97× |
| 60 | 新建骨骼旋转 | 2461 → 1 | 1 | 803631 → 392792 | 88.77 → 25.63 | 3.46× | 127.01 → 53.48 | 2.37× |
| 60 | 新建 Slot Alpha | 2461 → 1 | 1 | 811011 → 393092 | 9149.23 → 26.62 | 343.70× | 9120.76 → 54.24 | 168.16× |
| 60 | 逐手柄编辑 | 4860 | 60 | 1689420 | 106.83 → 95.72 | 1.12× | 214.78 → 201.77 | 1.06× |
| 60 | 整轨命令 | 4860 → 1 | 60 → 1 | 1689420 → 714946 | 106.83 → 39.12 | 2.73× | 214.78 → 78.44 | 2.74× |
| 60 | 高层整轨编辑 | 4860 → 1 | 60 → 1 | 1689420 → 714946 | 106.83 → 58.58 | 1.82× | 214.78 → 99.59 | 2.16× |
| 15 | 新建参数 | 1 | 1 | 100160 → 101338 | 7.22 → 7.44 | 0.97× | 20.38 → 20.60 | 0.99× |
| 15 | 新建骨骼旋转 | 616 → 1 | 1 | 201171 → 98492 | 17.82 → 7.90 | 2.26× | 33.23 → 20.61 | 1.61× |
| 15 | 新建 Slot Alpha | 616 → 1 | 1 | 203016 → 98567 | 699.49 → 8.16 | 85.72× | 710.90 → 20.56 | 34.58× |
| 15 | 逐手柄编辑 | 1215 | 15 | 422355 | 22.32 → 28.73 | 0.78× | 53.07 → 50.86 | 1.04× |
| 15 | 整轨命令 | 1215 → 1 | 15 → 1 | 422355 → 178816 | 22.32 → 10.67 | 2.09× | 53.07 → 23.96 | 2.21× |
| 15 | 高层整轨编辑 | 1215 → 1 | 15 → 1 | 422355 → 178816 | 22.32 → 15.56 | 1.43× | 53.07 → 31.47 | 1.69× |

高层整轨编辑调用 `Edit.replace_tracks`，包括请求分拆预检。整轨命令直接提交 `CommandMotionTracks`。两行都与基线的逐手柄编辑比较。脚本断言两种写法与逐手柄结果的完整动作相等，撤销后等于原动作。JSON 字节只计紧凑编码的命令数组，不含消息头、查询或响应。Local 同样用该值衡量载荷规模。

### Python 构造耗时

| 60 轨 | Local ms | Connected ms |
| --- | ---: | ---: |
| 新建参数 | 15.34 → 14.95 | 14.98 → 14.90 |
| 新建骨骼旋转 | 15.58 → 15.33 | 15.64 → 14.97 |
| 新建 Slot Alpha | 15.63 → 15.74 | 15.28 → 15.48 |
| 逐手柄编辑 | 25.84 → 29.62 | 25.55 → 26.20 |
| 整轨命令 | 25.84 → 13.97 | 25.55 → 13.28 |
| 高层整轨编辑 | 25.84 → 13.84 | 25.55 → 13.69 |

### 进程内存与阶段对照

Local 客户端峰值 RSS 为 108.1 → 117.9 MiB。Connected 客户端为 64.0 → 65.6 MiB，独立宿主为 66.0 → 78.9 MiB。峰值来自整轮进程的 `getrusage`，包含读回和验证。新脚本多执行两种整轨写入，不能用整轮峰值推断单次写入的内存变化。

在 60 轨 Slot 场景，单独切换存储后 Local 和 Connected 仍分别需要 9183.68 和 9106.38 ms。通用工作区合并后、Python 构造器切换前，分别为 55.44 和 142.95 ms，命令数仍为 2461。构造器切换后降至一条创建命令。不同阶段分开测量，不能将阶段差额相加。最初报告的 40 至 60 秒缺少相同的提交粒度和运行条件，表中的倍数只对应脚本基线。

## 编辑准入修复复测

以修复前的 `33b64e040` 为基线。同机 dev 构建，使用[同一基准脚本](../../../tools/benchmarks/motion-track-authoring.py)和独立 Connected 宿主。修复前后各跑三轮，每轮预热后每个场景各测三次。下表取三轮中位数的中位数，单位为 ms，计时包括打开 Draft、提交和发布。每轨 41 个键，所有场景的命令数、批次数和命令字节数均保持不变。

| 场景 | 15 轨 Local | 15 轨 Connected | 60 轨 Local | 60 轨 Connected |
| --- | ---: | ---: | ---: | ---: |
| 新建参数 | 7.29 → 7.84 (+7.5%) | 19.54 → 19.90 (+1.8%) | 24.88 → 26.42 (+6.2%) | 51.30 → 53.03 (+3.4%) |
| 新建骨骼旋转 | 8.16 → 8.41 (+3.1%) | 19.69 → 20.53 (+4.3%) | 26.32 → 26.42 (+0.4%) | 51.89 → 53.85 (+3.8%) |
| 新建 Slot Alpha | 7.75 → 8.32 (+7.4%) | 19.87 → 20.48 (+3.1%) | 28.41 → 26.57 (-6.5%) | 53.07 → 53.72 (+1.2%) |
| 逐手柄编辑 | 21.77 → 23.31 (+7.1%) | 47.87 → 51.09 (+6.7%) | 95.72 → 94.99 (-0.8%) | 206.30 → 203.72 (-1.3%) |
| 整轨命令 | 10.36 → 10.84 (+4.6%) | 22.60 → 24.55 (+8.6%) | 39.49 → 41.36 (+4.7%) | 80.71 → 81.29 (+0.7%) |
| 高层整轨编辑 | 16.20 → 15.84 (-2.2%) | 30.48 → 32.06 (+5.2%) | 61.09 → 60.38 (-1.2%) | 99.61 → 101.61 (+2.0%) |

12 个场景的耗时变化率中位数在 Local 为 +3.8%，Connected 为 +3.2%。增幅最大的是 15 轨 Connected 整轨命令，增加 1.95 ms。60 轨高层整轨编辑在 Local 减少 0.71 ms，在 Connected 增加 2.00 ms。三轮进程峰值 RSS 的中位数在 Local 为 117.8 → 118.2 MiB，Connected 客户端为 64.6 → 65.9 MiB，宿主为 79.1 → 80.9 MiB。

这些数据覆盖普通批量创作。共享调用、锁、反射插值和 ID 冲突等需要逐条验证的路径由回归测试检查正确性，未单独测量吞吐量。
