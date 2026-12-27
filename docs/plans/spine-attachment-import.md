# Spine 附件、动画与资源的导入保真度

2026-11-26 核对。Spine JSON 定义了七种附件。当前 Zipzi 导入器能接收其中六种，但成功导入的附件也可能失去原有的编辑能力。影响最大的是 `linkedmesh` 会失去与源网格共享几何的关系，含 `clipping` 的模型则会整次导入失败。下文记录现状，处理方案待定。[Spine 官方附件格式](https://en.esotericsoftware.com/spine-json-format#Attachments)

## 各类附件导入后保留什么

| Spine 附件 | Zipzi 中的结果 | 编辑或使用上的影响 |
| --- | --- | --- |
| `region` 图像区域 | 保留贴图、着色和 Region 类型标记，生成四顶点、两个三角形的网格。 | 宽高、平移、旋转和缩放已折算进顶点。原始值无法逐项读取或编辑。 |
| `mesh` 网格 | 保留顶点、三角形、UV，以及加权顶点的逐骨权重和骨局部绑定坐标。 | 原文件的外轮廓顶点数 `hull` 和手工边 `edges` 没有作为编辑信息保存。 |
| `linkedmesh` 链接网格 | 读取源网格的几何和权重，为链接附件创建独立 Mesh。源文件启用时间线继承时，保留动画来源引用。 | 在 Zipzi 中改源网格的顶点或权重，链接附件不会同步更新。 |
| `boundingbox` 包围多边形 | 保留为控制形状，保存多边形顶点及可选骨权重。 | 原编辑器的辅助显示颜色丢失。 |
| `path` 路径 | 保留为路径控制形状，保存控制点、可选骨权重、闭合标记、恒速标记和各段长度。 | 路径约束可使用该形状。原编辑器的辅助显示颜色丢失。 |
| `point` 点 | 保留为点控制对象，保存相对槽骨骼的位置和旋转。 | 原编辑器的辅助显示颜色丢失。 |
| `clipping` 裁剪多边形 | 遇到此类型即返回 `UNSUPPORTED_SPINE_FEATURE`，本次导入终止。 | 含裁剪附件的模型无法打开，裁剪顶点和结束槽也无法进入原生文档。 |

附件分派、Region 转换和链接解析位于 [附件导入器](../../crates/zipzi-spine/src/regions.rs)。顶点、权重和三角形的转换位于 [网格导入器](../../crates/zipzi-spine/src/mesh.rs)。

## 已验证的最小样例

使用 Spine 4.2.43 JSON，在默认皮肤的同一个槽中放入上述六种可接收的附件，并让链接网格继承源网格的时间线。通过工程导入接口打开，保存为 `.zipzi` 后重开，六个附件、三个控制形状及 Region 标记均保留。源网格和链接网格的 Mesh ID 不同，链接附件的时间线来源仍指向源附件。此样例核对了文档数据，播放画面和逐版本兼容性尚待验证。[工程导入入口](../../crates/zipzi-project/src/spine.rs)

在同一样例加入名为 `mask` 的裁剪附件，导入返回 `UNSUPPORTED_SPINE_FEATURE`，错误定位为 `skins.default.attachments.sprite.mask: clipping`。

## 附件之外的导入差异

以下对照使用同一批 Spine 4.3 JSON 和 atlas，分别交给 Spine 官方 TypeScript 运行时和 Zipzi 工程导入接口。成功导入的 Zipzi 样例均保存、重开并读取了原生文档。这轮验证覆盖数据与动作时长，纹理外观的影响来自采样设置，尚未逐像素比较。[对照使用的官方运行时版本](https://github.com/EsotericSoftware/spine-runtimes/tree/b06b747d09a5dbc9bf0b0e5aae5be59e3e97e16c)

### 导入成功，但时长或可编辑关系发生变化

| 对象 | 已确认的结果 | 对创作的影响 |
| --- | --- | --- |
| 全局物理轨道 | 导入时按当时已启用相应全局属性的物理约束，把一条全局轨展开成各约束自己的键。没有匹配约束时，这条轨直接消失。 | 新增约束或稍后启用全局风力，无法自然继承源动画的键。如果被丢弃的是最后一个键，原生动作还会变短。 |
| 事件定义与音频 | 已打键的事件保留名字、取值和音频路径。事件默认值被写到各个键上，未打键的事件定义消失。即使源目录有对应 WAV，工程导入也只收集图像资源。 | 修改事件默认值无法再联动原本使用默认值的键。单独分发这个 `.zipzi` 时，接收者能读到音频路径，但工程中没有声音文件。 |
| atlas 纹理采样 | 指定 `filter: Nearest, Nearest` 和 `repeat: x` 的 atlas 可以导入。原生 Mesh 重开后为 `texture_repeat = false`，导入器也没有保存页上的过滤模式。 | 像素画放大、UV 超出贴图边界时，显示效果可能与源资源不同。 |

全局物理的复现只需两条轨。给子骨在 0 和 0.5 秒打旋转键，再给全局风力在 0 和 2 秒打键。唯一的物理约束关闭 `windGlobal` 时，Spine 仍得到 **2 秒**动作，Zipzi 重开后只有旋转轨，时长 **0.5 秒**。只把 `windGlobal` 改成 `true`，两边就都是 2 秒。循环这个动作时，前一种情况会提前回到起点。[物理轨展开与动作时长计算](../../crates/zipzi-spine/src/clips.rs)

事件样例中，`step` 的默认整数值为 7，第二个键显式覆盖为 8。重开后两个键分别为 7 和 8，均保留音频路径 `tick`。解包后只有工程数据与 PNG，没有源目录里的 `tick.wav`，也找不到另一个从未打键的事件 `neverKeyed`。[工程资源导入](../../crates/zipzi-project/src/spine.rs) · [Spine 事件定义与键](https://en.esotericsoftware.com/spine-events)

### 会阻止整个模型导入的特性

| 源文件中的特性 | 验证结果 |
| --- | --- |
| Slider 约束 | 官方 `diamond-pro.json` 在 Spine 可读。Zipzi 在名为 `rotation` 的 Slider 处返回 `UNSUPPORTED_SPINE_FEATURE`。Slider 可以用一根骨骼的属性选择另一段动作的采样时刻，这关系到原生驱动模型怎样表达对动作的引用。 |
| 骨骼继承模式打键 | 静态继承模式可以导入。给子骨加一个切换到 `noScale` 的 `inherit` 键后，Spine 得到一条离散轨，Zipzi 返回 `INVALID_SPINE`，指向未识别的键字段 `inherit`。 |
| 分组绘制顺序 | 普通槽排序有对应轨道。在两个槽组成的分组内用 `drawOrderFolder` 交换前后顺序，Spine 可读，Zipzi 报该轨道不受支持。 |
| 槽的滤色混合或双色暗部 | 使用 `blend: screen`，或在设置姿势中指定非黑暗色，都会报不支持。已有 4.2 样本也覆盖了动作键上的非黑暗色，以及暗色始终为黑时可保留的亮色动画。 |
| 图集区域同名、索引不同 | atlas 允许同名区域用 `index` 区分。样例中的两个 `tile` 分别为索引 0 和 1，Spine 读到两个区域，Zipzi 按名称判重，返回 `ambiguous atlas region name`。 |
| 动作的编辑器显示颜色 | 给可正常读取的旋转动作加上 `color` 字段，Spine 仍读出原轨道，Zipzi 的 JSON 导入报 `animations.pose.color` 不受支持。仅有编辑元数据也会阻止整个模型打开。 |

对应实现与样本见 [约束导入](../../crates/zipzi-spine/src/constraints.rs)、[动作轨道解析](../../crates/zipzi-spine/src/clips.rs)、[atlas 区域解析](../../crates/zipzi-spine/src/atlas.rs)和[仓库内的双色槽样本](../../fixtures/spine_compat/dating)。源格式语义见 [Spine Sliders](https://esotericsoftware.com/spine-sliders) 和 [Spine atlas 格式](https://esotericsoftware.com/spine-atlas-format)。

## 后续评估时要回答的问题

- **链接网格与直接打帧。** 两个皮肤共享源网格、分别使用不同贴图时，原生 Attachment 如何引用共享的几何与权重？若用户直接在 Timeline 给 Mesh deform 打帧并叠加参数驱动，启用和关闭时间线继承的链接附件应各自得到什么结果？
- **裁剪范围。** 原生模型如何表达裁剪多边形、可选骨权重和结束槽？可用一个有前景、被裁剪内容和结束槽之后绘制内容的样例，逐项核对初次导入与保存重开后的画面。
- **编辑信息的保留范围。** Region 的原始变换、Mesh 的轮廓与手工边、控制对象的辅助色，哪些需要支持导入后继续编辑？确定范围后，再将对应样例纳入[统一原生创作模型方案](../archive/plans/unified-native-document.md)的验收。
