# Python SDK 动画创作 API 与随包文档

**API v1 定稿 · 2026-12-17 · 已实现**。v1 只标识 Python 动画创作接口。沿用现有 Session、Draft、Job 和原生工程格式。下文的接口示例是实现与测试依据。使用当前安装包可直接运行[只读盘点脚本](#example)。

**从一份确定的模型开始，在同一个 Draft 里检查和发布动作。** 作者用 `session.model` 查清角色靠什么动，用 `model.edit()` 编排参数、函数和动作，用 `edit.apply(draft)` 写入候选。预览直接读取 `draft.model`。保存重开后，仍能用对象、轨道、键和调用路径定位原来的编辑。

[完整调用](#api) · [对象和写入边界](#model) · [Function](#function) · [动作与复用](#motion) · [重开修改](#modify) · [采样和单轨对照](#selection) · [实测依据](#evidence) · [随包文档](#docs) · [验收](#acceptance)

| 交付范围 | 对外承诺 | 实现位置 |
|---|---|---|
| 基础 API | 发现、接线、编排、复制、引用、按 ID 修改、完整动作采样与对照 | 新增 `zipzi.animation`，两个宿主共用同一 Python 实现，调用现有查询、命令和 Job |
| 按能力启用 | `only`、`exclude` 和 Clip 的 `explain` 签名与行为在本文确定 | 使用[新增的 Runtime 能力](#runtime)。缺少能力时请求失败，完整采样仍可用 |
| 保持原生入口 | 播放队列、物理、事件、任意图编辑、其他轨道的写入、渲染和文件操作 | 继续使用 `zipzi.values`、`Draft.apply` 与 Session 方法。原型的 `Graph`、`Clip`、`inspect_pose` 不进入包的公开接口 |

<a id="api"></a>

## 1. 一次编排，先看候选再发布

**v1 接口示例**。已打开的 `session` 里有 Head、Neck 和 Eyes 插槽，尚无 Turn 与 ResponseAmount 参数。这里把[盲测](#evidence)简化为头颈和眨眼。保留原来的 Turn 键，便于核对第 30 帧。实际接手陌生模型时先查 `model.describe()` 和 `eyes.options()`。

```python
from zipzi import animation as a, values as v

model = session.model
head, neck = model.bones["Head"], model.bones["Neck"]
eyes = model.slots["Eyes"]
p = eyes.placeholders

edit = model.edit()
controls = edit.create_parameters(
    v.ParameterCreateSpec(runtime_id="Turn", name="偏头",
                          minimum=-1, maximum=1, default_value=0),
    v.ParameterCreateSpec(runtime_id="ResponseAmount", name="回应幅度",
                          minimum=0, maximum=1, default_value=0),
)
fn = edit.define("ListenResponse", inputs={
    "turn": a.axis(-1, 1), "amount": a.axis(0, 1),
})
angle = fn.curve("turn", {-1: -6.95, 0: 0, 1: 6.95}, unit=v.Unit.DEGREES)
weight = fn.curve("amount", {0: 0, 1: 1}, unit=v.Unit.WEIGHT)
fn.export({"head": angle, "neck": angle * (1.45 / 6.95), "strength": weight})

call = edit.call(fn, at="listen", inputs={
    "turn": controls["Turn"], "amount": controls["ResponseAmount"],
})
edit.rotate(head, call["head"], weight=call["strength"])
edit.rotate(neck, call["neck"], weight=call["strength"])

shot = edit.motion("听见了", fps=30, end_frame=90)
strength = shot.parameter(controls["ResponseAmount"], {0: 0.8})
turn = shot.parameter(controls["Turn"], {
    0: 0, 7: 0, 12: -0.105, 28: 1, 37: 0.879, 47: 0.923,
    55: 0.805, 72: -0.046, 82: 0, 90: 0,
})
blink = shot.attachment(eyes, {
    0: p["Eyes"], 28: p["half"], 29: p["low"], 30: p["shut"],
    32: p["low"], 33: p["half"], 35: p["Eyes"],
})

with session.draft("回应与眨眼", expected=model.version) as d:
    edit.apply(d)
    candidate = d.model
    motion = candidate.motions.by_id(shot.id)
    frame, = motion.at(30).sample(bones=[candidate.bones.by_id(head.id)])
    assert frame.slots[eyes.id].placeholder_id == p["shut"].id
    rotation = frame.bones[head.id].local_before_constraints.rotation
    assert abs(rotation - head.setup.rotation - 5.4751) < 0.0001
    # 若只想试做，在这里调用 d.cancel()。正常退出会发布整个候选。
```

一条幅度轨控制两根骨骼。眨眼独立于幅度。示例里的 `shot.id`、`strength.id`、`turn.id` 和 `blink.id` 是原生 ID，可随脚本结果保存。[重开修改](#modify)和[单轨对照](#selection)用这些 ID 继续。文件保存仍需单独等待 `session.save(...)`。

<a id="model"></a>

## 2. 读取、身份与提交

### 查角色

`Session.model` 与 `Draft.model` 每次访问返回一个只读 `a.Model`。前者固定 `QuerySourcePublished`，后者固定 `QuerySourceDraft`，含 Draft ID、base 和 sequence。`model.source` 可直接传给 Session 的查询、采样和观察，`model.version` 是对应的发布版本或 Draft 的 base。获取 Model 无需读取整份文档。

| 入口 | 结果与成本 |
|---|---|
| `model.describe()` | 返回 `ModelSummary`。`counts` 以 `v.ObjectKind` 为键，给出 `QuerySummary` 中的参数、网格、资产数及动作数，未统计的类型不放入映射。`motions` 是动作摘要元组，`capabilities` 是宿主能力名元组。无需读取键、几何或观察图 |
| `model.bones`、`.parameters`、`.slots`、`.skins`、`.meshes`、`.motions`、`.functions` | 可迭代的类型化集合。按宿主顺序读完各页。`items[name]` 精确匹配显示名，`items.by_id(id)` 只查稳定 ID，`items.match(pattern)` 对显示名做区分大小写的 glob 匹配，返回元组。参数另有 `.by_runtime_id(id)` |
| `model.bones.tree()`、`bone.parent`、`bone.children`、`bone.descendants()` | 树按父先子后展开，同级按文档顺序。根的父级为 `None`。骨骼记录给出 setup，局部和世界姿势从采样结果读 |
| `slot.placeholders`、`slot.options()` | 占位项以插槽为作用域。返回的 `SlotOptions` 有 `setup_placeholder_id`、`members`（`v.SlotMember` 元组）、`mappings`（以皮肤 ID 为键，值为本插槽的 `v.SkinEntry` 元组）。指定帧实际显示的成员读 `frame.slots[slot.id]` |
| `motion.tracks`、`motion.tracks.filter(kind=...)` | 动作按 `QueryMotionSummaries` 读取，保留 `v.MotionSummary` 的全部字段。直接轨按 `QueryMotionTracks` 读取，保留 `id`、`kind`、`target_id`、`curve_target`、`channel`、`key_count`。过滤使用 `v.MotionTrackKind`，返回同类集合 |
| `track.keys`、`track.keys.between(start, end)` | 按 `QueryMotionKeys` 取得带 ID 的键，区间以作者帧表示，含两端。同时间的键全部保留。键有 `time`（原生秒）、`frame` 和原生 `record`。数值键提供 `value`，附件键提供 `placeholder_id`。支持 `.by_id(id)`、`.at_frame(frame)` |
| `motion.calls`、`motion.presets` | 从 `QueryFunctionInstance(instance=motion.id)` 获取实际定义、驱动和应用，再按需查定义与调用。按 `.by_path(("eye",))` 定位一次出现，多层路径按从根到叶的顺序传入局部调用 ID。直接轨数不含嵌套调用。即使为 0，也要检查调用 |
| `model.functions`、`definition.detail()`、`definition.locations()` | 目录只读 ID、名称、可复用性和直接实例数。详情按需读轴、值端口、输出、单位、会话要求和预设。调用位置按根实例与路径分页。角色上的应用用 `model.applications.by_id(id)` 查找 |
| `model.meshes`、`mesh.record()` | 先用 `QueryMeshSummaries`，明确请求详情时才用 `QueryObjects` 取几何 |

单项查找要求唯一。零项或多项抛 `LookupError`，给出查找条件、匹配数及有限候选的类型、ID、父级或目标。集合允许空结果。`repr` 只用已有摘要，不触发 I/O。名称、runtime ID、定义 ID 与对象 ID 没有隐式互查。

读取对象的 `id` 只在所属范围内解释。直接轨键的完整身份为 `(motion_id, track_id, key_id)`，调用为 `(instance_id, path)`，应用为 `(instance_id, application_id)`。路径按元组保存，不拼接字符串。角色和动作各自的 `applications` 集合按实例作用域查找。未写入的新引用只提供身份和构造时已知的字段。

分页始终使用相同 source、过滤条件和宿主的 `next_offset`。仅当宿主明确报告[响应字节超限](../../../crates/zipzi-runtime/src/query.rs)时，当前页的 limit 减半，最小为 1，在原 offset 重试。单条仍超限，报告查询、位置和可用的摘要入口。不能区分限额原因时透传 `RESOURCE_LIMIT`。遇到 `STALE_SOURCE` 终止整次读取，从新 Model 首页重查，禁止拼接新旧页。

### 写入与失败

1. `model.edit() -> a.Edit` 绑定创建它的 Session 和精确 source。建图、编排、改键只记录意图。新对象预分配稳定 ID，临时引用仅供这份 Edit 接线。现有对象引用必须来自同一宿主、Session 和 source。重开、撤销、发布或换 Draft 后按 ID 重新解析。已经取得的字段和帧仍可离线读取。
2. `edit.apply(draft)` 是 Edit 的唯一写入口。发布版 Edit 要求同一 Session、`draft.source.base == model.version` 且 `sequence == 0`。候选版 Edit 要求 `draft.source` 与捕获值完全相同。Draft 必须是 `ready`。检查失败不发写请求。
3. 先校验依赖、单位、重复目标和能力，再按依赖顺序将参数、函数、动作和曲线命令交给**一次** `draft.apply(*commands)`，返回相同的命令结果元组。单批超限由作者显式拆分，禁止自动部分写入。成功后 Edit 封闭，重复提交或继续编排抛 `ValueError`。新值从新的 `draft.model` 读。一个改变内容的 Draft 发布只产生一步 Undo。
4. 未封装的命令直接交给同一 Draft 的 `apply`。先执行原生命令时，从执行后的 `draft.model.edit()` 开始编排。最后一次写入之后再预览。所有写入都进入同一候选，v1 无需另设预览编译器或原生命令注册接口。
5. 本地类型错误用 `TypeError`，非法数值、单位、作用域或冲突用 `ValueError`，说明操作、目标和修正方法。过期、缺少能力、宿主拒绝沿用 `zipzi.SdkFailure` 及其 code 和 details。确认入场拒绝后查 `draft.state`，普通已执行失败结束 Draft。结果未知时保留资源并用 `zipzi.recover_call(error)` 恢复原请求，禁止重发。复合读取也要从丢失响应的步骤恢复。遵循[现有生命周期](../../../crates/zipzi-python/client/python/zipzi/docs/lifecycle.md)。

<a id="function"></a>

## 3. 参数、Function 与 Signal

端口用字符串 ID 作映射键。`fn.input("turn")` 和 `call["head"]` 的查找方式也支持 `id`、`inputs` 和含连字符的端口名。定义、调用、导出、应用各有单独的身份。下文的手写类型均在 `zipzi.animation` 下，原生类型沿用 `zipzi.values`。

| 签名 | 语义 |
|---|---|
| `edit.create_parameters(*specs) -> Mapping[str, ParameterRef]` | 一到多个 `v.ParameterCreateSpec`，显式给非空且唯一的 runtime ID、显示名、范围和默认值。尊重指定的对象 ID，省略则预分配 UUID。按 runtime ID 返回引用，一个参数也用此入口 |
| `edit.define(name, *, inputs) -> FunctionBuilder` | 新建库定义。映射值是 `v.Domain`，键为有序端口 ID。`a.axis(lo, hi, *, default=0)` 构造不重复、6 位小数的 Control 轴，默认值必须在域内。纯传值用 `v.DomainValue(unit=...)` |
| `fn.input(port) -> Signal`、`fn.curve(port, keys, *, unit) -> Signal` | 输入可直接传给子调用。曲线只接受本定义的轴，坐标按轴单位，值按 `v.Unit`，新段线性。传值端口保留原值和按输出求值的依赖，禁止当采样轴使用 |
| `fn.export(outputs) -> None` | 一次给出非空的 `输出 ID → Signal` 映射并结束定义。只发布列出的端口。原生 `ScalarKey` 在库里自动导出的临时输出用同批 `RemoveOutput` 清除，再 `ExportOutput`。直接转发输入时显式生成 Identity 节点 |
| `fn.call(definition, *, at, inputs)`、`edit.call(definition, *, at, inputs) -> Call` | 前者在库定义内，后者在角色内。接收已完成的新定义或已查询的可复用纯标量定义。`at` 是所在定义内唯一的调用 ID。按端口 ID 全量传参，接收同作用域 Signal 或带单位的 `v.FunctionValueConstant`。角色调用还可直接传参数引用，单位为 Control |
| `edit.rotate(bone, signal, *, weight=1.0) -> ApplicationRef` | 输入为角色调用的 Degrees 输出。相对该组应用之前的局部姿势偏转。重复写同一骨骼按原生顺序处理，最后有效写入生效，零权重或未激活不覆盖。需相加时先组合再绑定 |
| `edit.drive(parameter, signal, *, blend, weight=1.0) -> ApplicationRef` | `v.ExpressionBlend.ADD` 和 `OVERWRITE` 接受 Control，`MULTIPLY` 接受 Ratio。每次绑定返回独立应用 ID，两种应用的权重均为 [0, 1] 常数或角色 Weight 信号 |
| `edit.set_weight(application, weight) -> None` | 只改指定的已有角色应用，保留源输出、目标、混合方式和顺序。使用 `PropertyAddressApplicationWeight`，不更改共用信号 |

`Signal` 记录 Edit、所属定义、单位和来源。支持 `x + y`、`x - y`（同单位信号）与 `x * k`（右侧 Ratio 信号或有限数）。左侧单位限 Control、Degrees、Distance、Ratio。表达式在所属定义内产生原生节点，复用同一个结果只产生一个节点。禁止跨图捕获、隐式单位转换、把 Weight 当 Ratio 或在 Python 中求值。Control 转 Weight 采用示例里的具名轴映射。跨定义先导出再调用。同一个 Call 的多个输出共享调用身份。具体端口和取值范围遵循[标量契约](../../../crates/zipzi-contract/src/function/scalar.rs)与[原生校验](../../../crates/zipzi-core/src/function/scalar.rs)。

<a id="motion"></a>

## 4. 动作、复制与引用

`edit.motion(name, *, fps, end_frame) -> MotionBuilder` 在当前 Edit 中创建一段非循环动作。名称须可用，fps 和结束帧为有限正数。起点为 0，终点可写、可采样。90 帧处结束的 30 fps 动作长 3 秒，按整数帧检查有 91 个位置，按半开区间交付视频有 90 帧。动作淡入、淡出均为 0，未设置事件或帧步进。

| 写法 | 目标与值 | 原生表示 |
|---|---|---|
| `shot.parameter(parameter, keys)` | 参数范围内的值，默认平滑插值，单键允许 | `MotionTrackTargetParameter`，`MotionCurveAutoSmooth`，轨道淡入淡出为 0 |
| `shot.bone(bone, channel, keys)` | `v.BoneChannel`。平移为模型单位，旋转和剪切为逆时针角度，均为局部偏移。缩放为乘数 | `MotionCurveEditWriteBoneKey`，新建连续段为线性 |
| `shot.attachment(slot, keys)` | 本插槽的占位项引用，`None` 写隐藏键。首键前用 setup，从切换时刻起保持到下一键 | `MotionCurveEditWriteSlotAttachment`，写占位项 ID，不固化某张网格 |
| `shot.copy_attachment(track, *, source_frames, at)` | 从已有直接附件轨复制闭区间，写入同一插槽的新轨 | 读取源键，生成独立的轨道和键 ID。源轨后续改动不传播 |

以上均返回 `TrackRef`。键集合为非空的 `Mapping[float, T]`，按帧排序，可用小数帧。参数、骨骼加通道、插槽分别构成目标。同一动作内重复声明同一直接目标、跨插槽占位项、越界、非有限值，或不同坐标在原生精度下重合，均在写入前拒绝。Python 字典构造时已经覆盖的同名键无法追溯。混合直接轨和引用预设时也检查目标冲突，v1 要求每个目标只有一个来源。

### 复制一次眨眼

下面的片段可替换第 1 节的 `blink = shot.attachment(...)`。源角色有一条匹配 Eyes 的附件轨。源第 49 帧已经切到半闭，复制后第 28 帧即半闭。第 28 帧以前沿用目标的 setup。

```python
tracks = model.motions["idle"].tracks.filter(kind=v.MotionTrackKind.ATTACHMENT)
source_track, = (t for t in tracks if t.target_id == eyes.id)
blink = shot.copy_attachment(source_track, source_frames=(49, 56), at=28)
```

1. 只复制当前 source 上的直接键。要求 `0 <= start <= end` 且在源动作内，映射后的整个区间在目标动作内。起点写入该时刻的最后一个有效选择。没有前键时用 setup，有显式隐藏时保留隐藏。起点已有键只写一次，再复制 `(start, end]` 内的切换。目标末键持续有效，不自动补回原眼型。
2. 目标帧为 `at + (source_frame - start) * target_fps / source_fps`，不取整。源时间与起点相同时直接使用 `at`。读取原生秒时，若最近整数帧按下述规则转回秒与原生值完全一致，使用该整数帧，否则保留子帧精度。区间中存在无法唯一还原的同刻切换时报错。
3. **写键、按帧查键和采样使用同一换算**。`seconds(f, fps) = f32(f32(f) / f32(fps))`，与 [Runtime 帧输入](../../../crates/zipzi-runtime/src/runtime/tasks.rs)一致。读取时先把 JSON 数值还原到原生精度。用原生秒判等，不用显示帧号或固定 epsilon 吸附邻键。未改时间的键直接沿用原秒值。Function 曲线的轴坐标遵循声明的域，只有动作帧与时钟帧用这条换算。

### 两次引用同一段 Blink

**v1 接口示例**。以下用[小猫样例](../../../fixtures/function/scalar/README.md)中的 Blink，分别引用 EyeOpen 参数和 Lid 旋转，两次到达源第 10 帧的时刻不同。父动作是 24 fps，源为 30 fps。

```python
from zipzi import values as v

model = session.model
source = model.motions["Blink"]
eye = model.parameters.by_runtime_id("EyeOpen")
lid = model.bones["Lid"]
edit = model.edit()
pair = edit.motion("Two", fps=24, end_frame=24)
first = pair.call(source, at="eye", frames={0: 0, 12: 10, 24: 0})
first.apply_presets(source.presets.for_parameter(eye))
second = pair.call(source, at="lid", frames={0: 0, 14: 10, 24: 0})
second.apply_presets(source.presets.for_bone(lid, v.BoneChannel.ROTATION))
with session.draft("两次引用 Blink", expected=model.version) as d:
    edit.apply(d)
```

- `shot.call(source, *, at, frames) -> MotionCall` 只声明一次引用。源必须是同模型中已有的可复用动作。`at` 为父定义内唯一的调用 ID。`frames` 将父帧映射到源帧，各自按自身 fps 转秒。v1 要求覆盖父动作首尾，值位于源动作含终点的范围内。用每次调用独有的线性时钟曲线，允许停留、变速和倒放。直接读取源定义的时间，不套用播放队列。
- `call.apply_presets(*presets) -> tuple[ApplicationRef, ...]` 明确列出要写入的应用，按给定顺序生成。每个调用恰好配置一次，空列表、重复、跨源或不支持的预设都拒绝。按目标查找要求唯一，也可用 `source.presets.by_id(id)`。预设 ID 来自源实例的应用，不拿输出 ID 或轨道 ID 代替。
- 编译为 `AddCall`、`ApplyPreset(source_instance=..., presets=...)` 和 `ArgumentKey`。依照[原生预设规则](../../../crates/zipzi-core/src/state/function_data/edit.rs)，排除事件、物理重置和需要外部权重来源的应用。源定义中的计算与键保持引用关系，所选目标映射在应用时复制。不会引入源动作的其他应用或重放事件。只需独立附件片段时用复制。

<a id="modify"></a>

### 重开后只改一处

**v1 接口示例**。重开第 1 节保存的工程，`motion_id` 和 `track_id` 分别取自先前的 `shot.id` 和 `strength.id`。如果已记录键 ID，直接用 `track.keys.by_id(key_id)`。示例先试改后取消。

```python
model = session.model
motion = model.motions.by_id(motion_id)
track = motion.tracks.by_id(track_id)
key = track.keys.at_frame(0)
head = model.bones["Head"]
before, = motion.at(28).sample(bones=[head])
edit = model.edit()
edit.set_key(key, value=0.4)
with session.draft("试改幅度", expected=model.version) as d:
    edit.apply(d)
    candidate = d.model
    changed = candidate.motions.by_id(motion.id)
    after, = changed.at(28).sample(bones=[candidate.bones.by_id(head.id)])
    assert before.compare(after, fields=("slots",)) is None
    updated = changed.tracks.by_id(track.id).keys.by_id(key.id)
    assert abs(updated.value - 0.4) < 1e-6
    delta = after.bones[head.id].local_before_constraints.rotation - head.setup.rotation
    assert abs(delta - 2.78) < 0.0001
    d.cancel()
```

| 方法 | 保留身份与写入规则 |
|---|---|
| `edit.set_key(key, *, value, frame=None, make_independent=False)` | 已有参数或骨骼数值键。用动作 ID、轨道 ID、键 ID 组装 `MotionKeyRef` 与 `MotionCurveEditMoveKeys`。保持键顺序，原生处理相邻手柄。只改值时不重新计算时间 |
| `edit.set_attachment(key, placeholder)` | 在原时刻替换已有附件键的选择，`None` 明确隐藏。先核对该时刻唯一键的 ID，再用 `WriteSlotAttachment`。禁止借此补键 |
| `edit.set_clock_key(key, *, source_frame, frame=None)` | 从 `motion.calls.by_path(("eye",)).clock.keys.at_frame(12)` 取得现有时钟键。用父 fps 处理横坐标、源 fps 处理纵坐标。只改该调用独有的时钟曲线，用其定义 ID 和键 ID 发 `FunctionEditMoveKey` |

三种方法都返回 `None`，不隐式插键。按帧查找无匹配或有多个匹配都抛 `LookupError`。同一 Edit 重复修改同一键、移动后越界或与邻键交叉、重合，均拒绝。时钟键的 `frame` 是父帧，`source_frame` 是源帧。

v1 的单键编辑只写本动作。用调用位置核对共享关系，两条直接参数轨共用曲线时默认拒绝并列出受影响的轨。仅参数轨支持 `make_independent=True`，在同一批中先执行 [`MotionCurveEditMakeIndependent`](../../../crates/zipzi-core/src/state/motion_curves.rs)，保留本地键 ID。时钟有其他读者、父定义本身被其他动作引用，或无法确认能独立修改时，拒绝局部编辑并给出引用路径。需要修改共享定义的脚本使用原生命令。

<a id="selection"></a>

## 5. 在同一帧看数值、画面和贡献

### 先查完整动作

`motion.at(frames) -> Pose` 固定 Model 的 source、动作 ID 与作者帧。接受单个数或非空有限序列，支持小数、重复和乱序，不排序、不去重。按 [`SampleInputClip` 的编辑基线](../../../crates/zipzi-animation/src/motion_editing_preview.rs)采样。非循环动作保持末姿势，循环动作在尾帧停留至下一周期，保留局部时间和循环序号。请求时间必须非负、有限且不超过宿主的采样上限，当前为 600 秒。播放激活、淡入淡出、物理和事件回放走已有的 `SampleInputAnimation` 接口。

| 签名 | 固定返回值 |
|---|---|
| `pose.sample(*, bones=(), parameters=None, slots=None, drawables=False) -> tuple[Frame, ...]` | 每个输入位置对应一帧，单帧也返回元组。对象筛选参数接受同源引用序列，`None` 表示全部，空序列表示不返回。筛选只影响结果字段 |
| `pose.observe(view) -> tuple[Observation, ...]` | `view` 为 `v.ObservationView`。每项有帧标识和 `packet`，后者是可直接用于 `zipzi.inspection.compare_packets` 的 header 与 PNG 字节对。需要 `gpu_observation` |
| `frame.compare(other, *, fields, atol=1e-5) -> Optional[Difference]` | `fields` 为非空字段名序列，可选 `bones`、`slots`、`parameters`、`drawables`。按字段顺序、稳定 ID 比较，离散值精确比较，浮点用非负有限绝对容差。相同返回 `None`，未采集的字段报错 |

`Frame` 为不可变数据。`parameters` 是参数 ID 到最终数值的映射。`bones` 按 ID 给出 `local_before_constraints`、`world`、`tip` 和激活状态。`slots` 按 ID 给出 `placeholder_id`、`member_id`、`mesh_id`。无占位项表示空，选中占位项但无成员表示未解析，有成员而无网格时需查控制对象。`drawables=True` 采集可见绘制对象的顶点位置与透明度。参数清单、可见姿势、原始动作记录和像素分别核对，不能用整个 `geometry` 的相等替代。

数值与观察共用同一份 Clip 输入。`Frame`、`Observation`、`Trace` 的 `stamp` 字段统一为 `source`、`motion_id`、`index`（从 0 开始）、`frame` 和 `selection`。完整动作的选择为 `None`。数值帧另有 `local_time`（秒）和 `loop_index`。离线比较允许不同 source 或选择，调用者负责配对。`Difference` 返回首个差异的 `path`、`left`、`right`、`left_stamp` 和 `right_stamp`，对象缺失也算差异。

当前单批上限为 64 个位置，按主机限制分批，保留全局序号。每批分别核实返回 source 与数量。输出过大时只对确定超限的只读批次缩小重试。中途 source 失效则整次调用失败，禁止静默刷新或返回部分成功。内部用完即释放 Job 和 Blob。无 GPU 时 `sample` 可独立运行，`observe` 明确报缺少能力。

<a id="runtime"></a>

### 只留一条轨，或看它给成片带来了什么

**v1 接口示例，依赖 Runtime 扩展**。三个轨道 ID 来自第 1 节，`view` 是同一观察视口。对照同一帧的几种输入时，始终从原来的 `pose` 派生。

```python
model = session.model
motion = model.motions.by_id(motion_id)
head = model.bones["Head"]
turn_track = motion.tracks.by_id(turn_id)
amount_track = motion.tracks.by_id(strength_id)
blink_track = motion.tracks.by_id(blink_id)
pose = motion.at(30)
full, = pose.sample(bones=[head])
without, = pose.exclude(turn_track).sample(bones=[head])
difference = full.compare(without, fields=("bones", "slots"))
solo = pose.only(turn_track)
trace, = solo.explain(head)
image, = pose.only(turn_track, amount_track).observe(view)
open_eye, = pose.exclude(blink_track).observe(view)
```

| 能力 | 契约 |
|---|---|
| `clip_selection_v1` | `pose.only(*items)` 严格保留指定项，空选择看编辑基线。`pose.exclude(*items)` 从完整动作扣除，空选择保留全部。项来自同源的 `motion.tracks` 或 `motion.calls`。两者都返回新 Pose。已有选择时禁止再选。重复、祖先与后代同时入选、未知、过期、跨动作或不支持的项报错并给出可选项 |
| `clip_trace_v1` | `pose.explain(target) -> tuple[Trace, ...]`。每个位置返回 `stamp`、`target`、按求值顺序的 `contributions` 和最终值 `result`。v1 接受参数或骨骼，骨骼追踪局部旋转并附最终世界姿势。带选择时同时要求 `clip_selection_v1` |

- 扩展共享的 `SampleInputClip`，`selection=None` 保持原有完整求值，有选择时携带 `mode`（`only` 或 `exclude`）和有类型的 `items`。直接轨用动作内的稳定轨道 ID，嵌套调用用根实例和局部调用 ID 的完整路径。选择一次调用覆盖该次调用映射到父动作的应用，保留其时钟，不连带同定义的其他调用。执行顺序始终按原图。v1 支持参数轨、骨骼标量轨、附件轨及仅写这些目标的可独立调用。无法分离的共享计算或不支持的写入必须在求值前拒绝，禁止漏算或悄悄改成完整动作。
- 在 [Runtime 的采样和观察路径](../../../crates/zipzi-runtime/src/runtime/tasks.rs)使用同一选择，覆盖普通曲线、骨架和嵌套应用。插槽的占位项、成员和最终图像必须来自同一次过滤后的解析，不能再扫描未过滤的附件键拼装 `slots`。选择发生在动作输入侧。默认参数、角色接线、权重、约束和皮肤继续正常求值。不得为 Turn 自动补幅度。求值不发编辑命令、不产生历史或额外事件。
- 扩展 `SampleRequest.function_target` 对 Clip 的支持。每条贡献记录根实例、调用路径、应用或轨道 ID、实际读取值及来源、权重、写前值、贡献值、写后值和未生效原因。排除的来源与被实际读取的默认值要分开。只有真实追踪才能下结论。播放追踪的位置用 `motion_positions.local_time` 对齐，不拿播放结果或静态 `QueryFunctionSources` 代替 Clip 追踪。
- 能力从 `runtime.capabilities()` 检查。缺失时向调用者报告 `SdkFailure("UNSUPPORTED_OPERATION", ...)` 和能力名。无选择的旧请求保持原有编码。新增字段、生成值、Runtime 和调用方一起更新。

### 第 30 帧的验收数据

以下七组来自完整《听见了》的对照实验。角度为 Head 相对初始局部姿势的偏移。最需要解释的是第二行。Turn 已达到 0.98473，幅度轨没有参与，默认幅度 0 经映射得到权重 0，头部因此没有偏转。

| 参与求值的轨道 | Turn | 共享幅度 | 头部偏转 | 眼睛 |
|---|---:|---:|---:|---|
| 空选择 | 0 | 0 | 0° | 睁 |
| 只留 Turn | 0.98473 | 0 | 0° | 睁 |
| 只留 Turn 和幅度 | 0.98473 | 0.8 | 5.4751° | 睁 |
| 只留眨眼 | 0 | 0 | 0° | 闭 |
| 排除眨眼 | 0.98473 | 0.8 | 5.4751° | 睁 |
| 排除 Turn | 0 | 0.8 | 0° | 闭 |
| 完整动作 | 0.98473 | 0.8 | 5.4751° | 闭 |

只留 Turn 的 PNG 与空选择逐字节一致。重开对照使用工程副本和临时 Draft，移除普通轨或附件键后采样并取消。这是期望结果的来源。正式 API 在求值时过滤。直接对附件轨使用 `MotionEditDeleteTracks` 会得到 `MISSING_MOTION_TRACK`。

<a id="evidence"></a>

## 6. 定稿依据与验证范围

### 陌生角色盲测

独立 Agent 使用全新上下文，拿到匿名工程、原型、小猫样例、随包文档和运行入口。任务是制作约 3 秒的回应动作，轻轻偏头、眨一次眼，让发梢和蝴蝶结稍后摆动，再回到起始姿势。要求统一调幅时保持眨眼时机，保留已有动画，交付工程、视频和可重跑脚本。创作期间没有提供模型结构或接线提示。

[小猫样例](../../../fixtures/function/scalar/README.md)有单独的 `Blink` 动作。盲测角色有 37 根骨骼、17 个网格、0 个参数，只有一个 6 秒的 `idle`，包含 44 条骨骼标量轨和一条 13 键的插槽附件轨。两者的“眨眼”需要不同的实现路径。

**成功迁移的能力。** Agent 先用两个参数试出 −8° × 0.8 = −6.4°，再将 8 组动作节奏和 1 个幅度接入 `ListenResponse`。一次调用输出 25 个角度和 1 个共享权重。独立的附件轨控制眨眼。创作者用帧号编排节奏，用同一姿势的数值和 PNG 检查结果，保存后重新打开并试改单键。

| 盲测中发生的事 | 额外工作或风险 | 对应的 API 决定 |
|---|---|---|
| `inventory` 只列出动作名称和时长，找不到独立的眨眼 | 追查轨道类型，采样前四个附件键，再将 `slots` 中的网格 ID 映射到眼型。依赖单插槽、键顺序和名称前缀 | 展示轨道目标、占位项、皮肤映射与当前解析结果。指南从“角色如何眨眼”引导选择路线 |
| `records` 以每页 64 条读取完整网格，触发 `RESOURCE_LIMIT` | 复测每页 8 条仍失败，4 条需 5 页。网格摘要一页读完 | 默认查摘要，按需读详情。对超限页提供具体恢复动作 |
| 原型能写参数和骨骼，眨眼需手写 `MotionCurveEditWriteSlotAttachment` | 最终使用 `d.apply(*clip.commands(), *blink)`。默认分层预览漏掉眨眼 | 直接采样实际候选，涵盖附件和额外的原生命令 |
| 新建参数和修改已有键都要回到原生命令 | 创建 9 个参数后重新查询，重开后为改一个键组装轨道和键引用 | 批量创建直接返回引用，已有动作按稳定 ID 编辑 |
| 重开后比较整个 `geometry`，误报原动作被改 | 递归比较发现 5 个检查位置均只有 `geometry.parameters` 从 0 项增至 9 项 | 按验证目的分别比较原动作、可见姿势、参数和画面，给出首个不同字段 |

启动器记录了 10 次脚本执行，两次异常均由创作者自行定位。创作者事后首选改进插槽发现与编排、摘要与分页、已有键编辑。[单轨实验](#selection)由复核者另做。结论来自一次 Local 任务，未验证其他 Agent、Connected 或编辑器交互。

**独立验收结果。** 视频解码为 90 帧，30 fps。工程检查含终点的 91 个位置。头部局部偏转第 28 帧达 5.56°，蝴蝶结与长发末端的最大局部摆幅分别在第 36、41 帧。将第 0 帧幅度从 0.8 改为 0.4，25 根运动骨骼的局部角度增量减半，最大误差约 0.000015°。降至 0 后偏转消失，三组眼型序列相同，均在第 30–31 帧全闭。干净副本重跑后 91 个姿势一致，原 `idle` 记录及 181 个位置的骨骼、插槽、可见网格位置与透明度一致。

### 定稿前的原生命令验证

在本分支的 **Local 和隔离的 Connected CPU 测试宿主**上，用工程副本和现有 SDK 命令验证了以下行为。另用包外临时原型执行了第 1 节主例、第 4 节的附件复制替换片段、双调用和重开试改示例。原型只覆盖这些成功路径，实际写入和求值均由宿主完成。GPU 观察只在 Local 验证。这轮原型验证未覆盖生产 Editor、安装包中的新接口和新增的 Runtime 能力。实现后的结果见[验收记录](#results)。

| 检查 | 结果 | 对接口的影响 |
|---|---|---|
| 第 1 节的两个参数、两条曲线、一次乘法、两根骨骼、三条直接轨 | 一批写入，Draft sequence 为 1，发布增加一步 Undo。定义只导出 head、neck、strength。第 28 帧偏转 5.56° 和 1.16°，第 30 帧为 5.4751° 和 1.1423° | 显式导出决定公开端口，完整动作直接从候选读取 |
| v48 副本另存为 v53，再按稳定 ID 试改、取消、发布和撤销 | 第 0、28、29、30、31、32、33、35、90 帧的骨骼和插槽在候选、发布和重开后吻合，Local 的 PNG 逐字节相同。原 idle 记录相同。幅度改为 0.4 后第 28 帧头部为 2.78°，键 ID 和九处眼型不变 | 对照可见字段，保留键身份。试改后显式取消 |
| 把 30 fps 的附件键从第 49–56 帧复制到第 28 帧 | 目标 24 fps 时，直接把双精度秒转成 f32，第二键写在 1.200000048 秒，Runtime 对第 28.8 帧取到 1.199999928 秒，仍显示 half。按第 4 节公式写键后该帧准确切到 low。30、24 fps 均通过，Local 还验证了 60 fps | 换算顺序是离散键正确性的一部分 |
| 同一 Blink 两次调用 | 父动作直接轨数为 0，有两个实际应用。重开后将 eye 调用第 12 帧指向源第 0 帧，EyeOpen 从 0 变为 1。lid 调用在第 12、14 帧仍为 15.428572°、18°，源定义和另一条时钟不变。Undo 恢复 | 必须查调用、按应用选预设、按路径改时钟 |
| 两条参数轨共享同一曲线 | 直接改第二条的键使两条都从 0.8 变成 0.4。撤销后在同一批中先拆分再改，结果为 0.8、0.4，第二条的本地键 ID 保持不变 | 默认拒绝共享修改，显式拆分后才改本地键 |

<a id="docs"></a>

## 7. 随包文档按创作任务组织

### 入口先回答“我手上的模型能怎么动”

改版前的[随包 README](../../../crates/zipzi-python/client/python/zipzi/README.md)按文档类别导航。[guide.md](../../../crates/zipzi-python/client/python/zipzi/docs/guide.md)已有任务表，但从安装到陌生角色创作之间还缺一条完整路径。比如，网格摘要在 PSD 小节，Function 接线在分页查询下面，参数曲线在 Job 和 Blob 下面，[插槽示例](../../../crates/zipzi-python/client/python/zipzi/docs/rig.md#read-and-edit-slot-animation)从已知 `clip_id` 和 `slot_id` 开始。[动画示例](../../../crates/zipzi-python/client/python/zipzi/docs/animation.md)从绑定三角形开始。知道类型名的人可以查到细节，只有动画目标的人很难决定第一步。

安装包 README 首屏按以下任务链接到对应章节与可运行配方，沿用随包文档的语言。

| 我现在要做什么 | 先做哪一步 | 看什么结果，再去哪里 |
|---|---|---|
| 打开一个陌生角色 | 选择 Local 或 Connected，确认目标 Session，运行只读盘点 | 先看动作、轨道类型、参数和骨骼。参数为空仍然继续查插槽与骨骼轨 |
| 让它眨眼 | 查动作摘要、轨道目标和 Function 输出 | 有独立动作先确认其目标。已有眼睛参数就采样验证。发现附件轨就查键、插槽和皮肤。都没有时先确认素材和可用控制 |
| 偏头并让发梢跟随 | 看骨骼树和当前姿势，结合观察图定位末端 | 只调时间可直接键控。需统一调幅时，做一个角度输出和一个权重，验证两档幅度后扩展到多根骨骼 |
| 复用动作又不带入其余轨道 | 区分复制键、引用定义、应用预设，检查实际目标 | 说明哪些选择当前已支持、哪些需要显式重建。示例检查另一个调用与源动作是否保持不变 |
| 参数有值但画面不动 | 对齐帧、source、启用状态，查局部量和应用权重 | 检查默认值、后续写入、约束和皮肤。指出哪些证据来自播放追踪，哪些来自静态查询 |
| 只改已保存的一个键 | 按轨道和键 ID 在 Draft 中试改，读取候选姿势 | 先比较后取消，再演示发布、另存、重开，确认原动作与眨眼时间不变 |

### 每一页承担什么工作

以下文件除特别标明外均相对 `crates/zipzi-python/client/python/zipzi/`。按任务分配唯一的详细说明，其他页面链接过去。

| 位置 | 实施内容 |
|---|---|
| `README.md`、`docs/getting-started.md` | 保留首次安装与新建工程路径。并列增加“我已有工程”，给出如何从 `importlib.resources.files("zipzi")` 找随包文档，如何只读检查已打开文档或本地副本。说明谁拥有 Session，避免自动关闭用户的工程 |
| `docs/guide.md` | 第一屏放任务索引、能力检查、从名称到稳定 ID 的例子。保留通用分页与资源生命周期入口。修正 [Function 目录示例](../../../crates/zipzi-python/client/python/zipzi/docs/guide.md#inspect-a-function-and-its-uses)只取首个目录页且关联查询未固定 source 的问题 |
| `docs/animation.md`、`docs/rig.md` | 保留从零创建的例子，新增从已有动作找到插槽、区分占位项和当前网格、重建一次眨眼的完整路线。覆盖多个插槽、换皮、隐藏和无独立 Blink。明确秒、作者帧、局部偏移与世界角度 |
| 新增 `docs/functions.md` | 用同一个最小角色贯穿参数、采样轴与值端口、角度与权重、定义与调用、导出与绑定、预设与重定时。先跑通“一个参数带动一根骨骼”，再复用同一输出，最后只改一个调用。现有依赖 Smile、Turn 等工程的片段标明前置条件，并给随包可构建的等价小例子 |
| 新增 `docs/diagnostics.md` | 以症状开头，给出最短复现、预期数值、检查顺序和修复动作。对照 `SampleInputClip` 与 `SampleInputAnimation`、静态来源与实际贡献、已发布与 Draft。链接 [lifecycle.md](../../../crates/zipzi-python/client/python/zipzi/docs/lifecycle.md) 的恢复规则 |
| [docs/recipes.py](../../../crates/zipzi-python/client/python/zipzi/docs/recipes.py) | 用公开的动画接口串起摘要分页、插槽解析、分批采样和对照，避免在配方中维护第二份实现。保留一个短小的原生命令展开例，便于 Agent 跳出配方继续组合 |
| `zipzi.describe` 与 `docs/reference/` | 让常用类型和方法可反查相关任务、下一条查询、单位与常见错误。扩展[生成器中的导航](../../../crates/zipzi-python/tools/codegen/reference.py)和离线帮助来源，沿用同一份任务映射。字段含义在契约或公开 docstring 维护，生成页不手改 |

### 示例应成为可执行的引导

每个任务开头标明适用宿主、前置对象、读写副作用和可选能力。接着给出最短成功路径、预期输出、一个可控改动和一个失败分支。最后链接底层类型和下一项任务。随包示例分为以下两类。

- **完整示例**可从安装包直接执行。只需用户提供的工程路径，或用随包配方创建最小场景。文档测试不依赖仓库 checkout、本地私有模型或预先知道的 UUID。
- **连续片段**标明从哪一个例子继承 `session`、source 和对象 ID。同一页按顺序执行，不让读者猜变量从哪来。

未实现的接口示例仅留在本文。每项能力通过安装包测试后再将示例放入随包指南，给出能力检测与不支持时的准确说明。

<a id="example"></a>

### 现有 SDK 示例 · 没有 Blink，怎么找出角色的眨眼方式？

**现有 SDK，可运行，Local，只读，无需 GPU。** 已安装 `zipzi-native` 时保存为 `discover.py`，执行 `python discover.py /path/to/model.zipzi`。仓库内开发用 `./tools/dev-python` 运行该脚本。若已连接目标文档，可直接对该 Session 调用 `inspect_tracks(session)`，跳过末尾 Local 启动段。

```python
from pathlib import Path
import sys
import zipzi
from zipzi import values as v

def inspect_tracks(s):
    source = s.source

    def rows(query, record, **filters):
        offset = 0
        while offset is not None:
            page = s.query(query(offset=offset, limit=32, **filters), source=source)
            yield from page.records(record)
            offset = page.value["next_offset"]

    for m in rows(v.QueryMotionSummaries, v.MotionSummary):
        print(m.name, m.id, m.fps, m.track_count)
        if m.track_count == 0 and "function_inspection" in s.runtime.capabilities():
            root = s.query(v.QueryFunctionInstance(instance=m.id), source=source).value
            print("  definition", root["definition"], "applications", len(root["applications"]))
        for t in rows(v.QueryMotionTracks, v.MotionTrackSummary,
                      clip=m.id, kind=v.MotionTrackKind.ATTACHMENT):
            print("  slot", t.target_id, "track", t.id, "keys", t.key_count)
            if t.target_id is None:
                continue
            address = v.ObjectAddress(kind=v.ObjectKind.SLOT, id=t.target_id)
            slot, = s.query(v.QueryObjects(addresses=(address,)), source=source).records(v.Slot)
            print("  choices", slot.name, [(p.name, p.id) for p in slot.placeholders])

with zipzi.local() as runtime:
    session = runtime.sessions.create()
    with session.open(Path(sys.argv[1]).resolve()) as job:
        job.wait()
    inspect_tracks(session)
```

**读结果。** 每个动作先列名称、ID、fps 和轨道总数。缩进行列出附件轨的目标、轨道 ID 和键数，再定向读取对应插槽和可选占位项。零直接轨的动作在支持 Function 查询时还会列出定义与实例应用数。整个过程无需加载完整动画记录或网格几何。

| 实测输入 | 应看到什么 | 下一步 |
|---|---|---|
| 盲测原模型 | `idle`，30 fps，45 条轨。`Eyes` 附件轨有 13 个键，可选 `Eyes`、`half`、`low`、`shut` | 用 `QueryMotionKeys` 按动作和轨道 ID 分页读 `AttachmentKey`，查看每次切换的 `time` 和 `placeholder_id` |
| 盲测交付工程 | 原动作仍在，新增“听见了”，10 条轨，其中附件轨 7 键 | 用 `sample_clip_frames` 读取第 28–35 帧的 `slots`。核对第 30、31 帧闭眼，第 35 帧恢复 |
| Smile 样例 | 有 `Idle`、`Happy`、`Blink`，没有附件行。`Idle` 有 0 条直接轨、2 个应用 | 去掉 `kind` 条件，检查 `curve_target`、骨骼通道与函数调用。没有附件行只说明没有这类轨道 |

**怎样认出眼型？** 在这个角色里，睁眼占位项叫 `Eyes`，实际显示的网格叫 `Eyes_open`。直接查找 `open` 会漏掉它。按稳定 ID 查皮肤映射，再在各切换点核对实际解析到的成员。若为网格，用 `QueryMeshSummaries` 关联名称，必要时观察切换前后的图片。隐藏、未解析或控制对象要单独处理。复用时写占位项，不能硬编码某张网格的 ID。若没有任何动作，转查角色的参数、函数、插槽和骨骼。

### 出错时给出可操作的下一步

| 症状 | 先检查 | 引导读者怎么做 |
|---|---|---|
| `RESOURCE_LIMIT` | 是查询响应、输入批次还是采样输出超限 | 列图层改读摘要。完整对象按字节限制调整页大小。分批采样保留同一 source 和原始时间顺序 |
| 屏幕和采样不一致 | 是否比较了相同 source、局部时间、视口及播放模式 | Draft 编辑后重新取得候选 source。播放模式核对激活、淡入淡出和局部时钟。无 GPU 时报告跳过的图像验证 |
| `INVALID_SAMPLE_INPUT` 出现在追踪请求 | 是否给 Clip 输入传了 `function_target` | 检查 `clip_trace_v1`、目标和选择项。缺少能力时保留完整采样，明确说明追踪限制 |
| 保存重开后断言失败 | 是对象身份、配置、姿势还是显示差异 | 固定帧与对象 ID，对角度给容差，按预期变化排除新增元数据。不能把跨重开的 content 身份或整个 `geometry` 的相等当成画面一致 |
| 提交失败或响应丢失 | 检查 `draft.state` 和 `OutcomeUnknown` | 区分入场拒绝、已执行失败和结果未知。结果未知时先恢复原调用，避免重复创建对象或发布 |

<a id="acceptance"></a>

## 8. 实施与验收

以下均为发布前需要通过的门槛。第 6 节的探针不能代替对公开方法的测试。

| 顺序 | 交付内容 | 必须验收 |
|---|---|---|
| 1 | `zipzi.animation`、Session 与 Draft 的 Model 入口、只读发现和盘点指南 | 同名、空集合、0 参数、0 直接轨的嵌套动作、多插槽、多皮肤、隐藏和未解析成员。验证分页无丢失或重复，单条超限能定位，过期 source 停止。列网格不取完整几何 |
| 2 | Edit、参数、函数和直接动作 | 从可重建的小场景执行第 1 节。检查导出集合、共用权重、端口重名、单位与范围拒绝、跨作用域引用、批次失败。核对候选与发布、撤销和重开。原生命令追加后仍可完整预览 |
| 3 | 复制、嵌套调用、已有键和应用权重修改 | 复现第 6 节的帧率、双调用和共享曲线用例。再测起点无键、隐藏、越界、同刻冲突、父子帧率不同、反向与停留、另一应用不变。错误引用不得插键或覆盖其他轨 |
| 4 | 完整动作的帧结果与对照，Local 和 Connected 共用测试 | 单帧、跨批、乱序、重复、循环尾、过期和无 GPU。重开后逐帧比较 91 个位置的眼型。原动作记录和 181 个位置的可见姿势保持一致。验证取消、Undo、超限及 `OutcomeUnknown` 的请求恢复 |
| 5 | Runtime 的选择与追踪，契约、生成值和调用方同步 | 复现[七组结果](#runtime)。覆盖空选择、无效 ID、两个同源调用、时钟、未激活、零权重、覆盖、约束和缺能力。数值与图像同源同选择，检查过滤后的插槽解析。确认版本、历史、事件游标不变，原播放追踪不回归 |
| 6 | 随包任务入口、可执行示例、生成参考和独立盲测 | 在无仓库的安装环境里运行示例。新上下文只给 SDK、陌生工程、目标和交付要求。分别记录只换文档与启用新 API 时的发现路径、失败恢复、退回原生命令的原因，独立复跑和检验非目标对象 |

随包代码块使用 `<!-- example: 名称 -->`，沿用 [installed_example 和离线链接检查](../../../crates/zipzi-python/tests/test_kernel.py)，从安装资源提取执行并断言行为。手写 API 的签名和 docstring、Rust 契约和生成源一起维护，按 [Python SDK 开发说明](../../../crates/zipzi-python/README.md)选择对应验证。自动化用可重建的小场景，盲测模型仅用于本地复核。

```sh
uv run --locked python crates/zipzi-python/tools/generate.py --check
./tools/test-sdk.sh python
./tools/test-sdk.sh python --discovery
./tools/test-sdk.sh python --recovery
./tools/test-sdk.sh python-connected
./tools/test-sdk.sh python --observation
```

最后一项要求可用 GPU。涉及 Runtime 时另跑受影响的 Rust 契约和求值测试。导航、措辞和示例可根据盲测继续改进，调整公开签名或语义时同步更新本文、调用方与验收用例。

<a id="results"></a>

### 实现与复验记录

在 macOS 上用 Local 和隔离的 Connected 测试宿主验收。安装包验证使用独立环境，GPU 观察使用 Local。未运行生产 Editor。原生工程格式和版本保持不变。

| 阶段 | 复验结果 |
|---|---|
| 1 | 从 Session 与 Draft 获取绑定到各自 source 的 Model。用同名对象、空匹配、摘要分页、响应超限和过期读取检查发现路径。 |
| 2 | 在一个 Draft 批次里写入参数、函数、共享权重和直接轨。检查端口与作用域错误、候选采样、发布和撤销。 |
| 3 | 按帧率转换附件键，检查隐藏和起点保持状态。用同源双调用与共享参数曲线检查重定时、拆分和按 ID 试改。 |
| 4 | 验证乱序、重复帧、跨批对照及请求恢复。保存重开和原动作逐帧对照另用下述盲测工程复验。 |
| 5 | 第 30 帧七组选择通过。只留 Turn 时默认幅度使权重归零，PNG 与空选择相同。在新 API 盲测工程第 37 帧排除眨眼轨后，插槽、可见网格和 PNG 同步恢复睁眼。 |
| 6 | 从安装资源提取示例并顺序执行，检查离线链接、签名、类型和生成漂移。两组盲测都交付可重跑脚本、独立工程和三秒视频。 |

上述 Python 门槛、Pyright、`zipzi-contract`、`zipzi-animation` 库测试与 `motion_editing_preview`、`zipzi-runtime` 的 `spatial` 测试均通过。可重建用例见 [animation_cases.py](../../../crates/zipzi-python/tests/animation_cases.py)。

### 两组独立盲测

两个全新上下文的 Sol 测试者各自只拿到安装包、同一份匿名工程、动作目标和交付要求。工程有 37 根骨骼、17 张网格、0 个参数，原动作 idle 共 45 条轨。两组都找到了 Eyes 的四种眼型。

| 条件 | 发现路径与失败恢复 | 结果 |
|---|---|---|
| 只换文档，沿用 `67a7a5600` 客户端 | 从 README、打开工程、盘点进入动画、插槽和函数指南。旧包缺少 `session.model` 和 `zipzi.animation`，改用原生集合和轨道查询。在可取消的 Draft 中查定义，确认标量调用的自动导出，再给新建空动作写参数轨和附件键。 | 第 30 帧偏头 7.65°，发梢第 38、39 帧达峰，蝴蝶结第 44 帧达峰。幅度从 0.85 改为 0.425，四根骨骼的旋转增量减半，第 25–26 帧仍闭眼。 |
| 启用新 API | 从盘点、眨眼和共享权重示例进入 `describe()`、骨骼树、动作轨和插槽选项。第一次漏解包 `open_or_attach`，查看签名后修正。进入新上下文后复用旧骨骼引用被拒绝，改按 ID 重新解析。编辑全程使用新 API，原生查询用于核对完整 idle，视频用原生渲染。 | 复制原第 48–56 帧到新动作第 34 帧。头颈、发梢、蝴蝶结分别在第 29、35、39 帧达峰。幅度从 1 改为 0.5，11 根骨骼的旋转增量减半，第 37–38 帧仍闭眼，眼型和解析网格逐帧一致。 |

新 API 组用每三帧一个采样键实现缓动。高层构建器未提供逐段曲线手柄，指南给出原生编辑入口。根据两组反馈，随包文档补充了打开已有工程的返回值、切换 source 后重新解析对象、原生查询记录的包装层和单键幅度轨写法。

独立复跑时将两份脚本和输入分别复制到空输出目录。重开后核对原 idle 完整记录和 181 个采样位置，再将两次生成的新动作分别与各自交付结果对照 91 个位置。检查覆盖 37 根骨骼、插槽及 14 张可见网格的位置和不透明度，数值容差为 `1e-5`。四个视频逐帧解码均为 30 fps、90 帧，时间戳为 `i / 30`。工程采样包含结束位置，视频使用半开区间。模型、输出和临时脚本仅留在本地。
