# Spine 导出

首版面向在 Zipzi 里建骨、绑权重、做动作，然后把角色交给 Spine 或游戏运行时的人。建议导出 **Spine 4.3 骨骼 JSON、同名 atlas 和独立 PNG**。动画师应能在 Spine 中通过「Import Data」打开角色、继续编辑并另存为 `.spine` 工程。游戏引擎则能用对应版本的官方运行时加载同一套文件。[Spine 数据导入](https://esotericsoftware.com/spine-import) · [独立图片与图集](https://esotericsoftware.com/blog/Importing-skeleton-data)

默认输出 Spine 4.3.26。对于无缩放继承的子骨依赖 Spine 4.2 的祖先重算或后续约束读取局部姿态语义的原始 4.2 模型，输出 Spine 4.2.43。两个版本均从当前原生文档生成可编辑骨架、约束与动画，包括后来修改的权重、骨骼和动作。Spine 要求导出数据的主、次版本与目标运行时匹配。[Zipzi 的版本转换](../../crates/zipzi-spine/src/compat.rs) · [Spine 版本规则](https://esotericsoftware.com/spine-versioning#Synchronizing-versions)

Spine 裁剪与 Cubism 蒙版的语义差异、渲染复用方案和待验证问题见[裁剪与蒙版记录](spine-cubism-clipping.md)。

## 2026-12-02 实施与验收

Editor 的「文件 → 导出 → Spine」和 SDK 的 Spine 导出作业都从冻结文档生成同一套文件。`skeleton.json`、`skeleton.atlas` 和 `images/*.png` 可交付给与骨架 JSON 匹配的 Spine 版本。`export-report.json` 记录托管文件指纹及动作的循环、淡入淡出设置。重复发布使用暂存目录和来源路径保护。此前成功导出的文件在预检失败时保留。

| 场景 | 已验证的结果 |
| --- | --- |
| 原生建模、导入保留 Slot、导入合并 Slot | 从零创建两骨、刚性手掌、双骨加权袖口和静止背景。在换序、重置键前后及键间比较重导模型的顶点、UV、可见性和顺序。同一原生样例还直接与官方 4.3 运行时比较设置姿势和 9 个动作时刻，覆盖动作时长、当前附件、绘制顺序与按 UV 配对的世界顶点。保留或合并 Slot 的另外两份弯肘样例分别验证原始骨局部绑定点。 |
| 原生编辑与保存 | 保存并重开修改过骨名、蒙皮权重及影响项偏移的样例。导入的附件 deform 与新增键共同进入产物。保护源路径、拒绝覆盖非托管文件及重复发布的回归通过。 |
| 官方运行时 | 对照独立参考和实际导出文件的设置姿势及 61 个连续播放帧。覆盖骨世界矩阵、双骨 IK、Transform、换皮后的加权路径、Physics reset、刚性及加权附件、槽颜色、附件切换、事件、换序与越界 UV。数值误差门槛为 0.0002。 |
| 兼容性诊断 | 检查所有皮肤和动作。有效的 Cubism 参数绑定、变形器、蒙版或合成依赖会阻断。空参数可以导出。序列帧和改变回退的初始皮肤叠层给出定位。链接附件输出为各自可编辑的网格，继承的变形键一并复制。支持裁剪附件和 screen 槽位混合。默认附件与命名皮肤在同一 Slot 占用同名占位符时，Spine Editor 会拒绝导入，预检同时给出两端引用。 |
| Spine 编辑器 | 本机 Spine 4.3.26 Trial 通过「Import Data」载入发布的 JSON，识别外部图片、网格、动作及四类约束。编辑加权路径后长度由 12 变为 12.41。移动 IK 目标后双骨链随之转动。权重面板列出两根影响骨，时间轴可移动附件 deform 键。本次验收以官方运行时播放对照通过为准。试用版禁用工程保存。[Spine 官方试用版说明](https://us.esotericsoftware.com/spine-download) |

以下命令从仓库根目录运行。官方对照需要本地 `third_party/spine-runtimes` 的 4.3 源代码和 Node 24 或更高版本。设置 `ZIPZI_SPINE_EDITOR_FIXTURE` 可以保留发布目录，供编辑器直接打开。如需额外验证授权版的工程保存与重开，可将 `ZIPZI_SPINE_EDITOR` 设为编辑器可执行文件的绝对路径。同一测试会用官方 CLI 将 JSON 导入临时 `.spine` 工程，在第二个进程重开、重新导出 JSON，并再次运行逐帧对照。[Spine CLI 的导入和导出参数](https://en.esotericsoftware.com/spine-command-line-interface)

```sh
cargo test --locked -p zipzi-spine --test bones
cargo test --locked -p zipzi-spine --test bones native_elbow_frames_match_official -- --ignored
cargo test --locked -p zipzi-project --test spine_workflows
ZIPZI_SPINE_EDITOR_FIXTURE="$PWD/target/spine-editor-acceptance" \
  cargo test --locked -p zipzi-project --test spine_workflows published_spine -- --ignored
cargo test --locked -p zipzi-runtime --test runtime spine_export_job
./tools/test-editor.sh ui headless_tests::transfer
```

## 什么样的模型可以导出

首版一次导出整个模型，包含设置姿势、全部皮肤和动作。从这些内容沿几何父级、蒙皮影响、槽成员、皮肤条目、约束目标、参数绑定和动作轨道追踪依赖。这样，在备用皮肤里才会显示的 Mesh 和可由外部参数驱动的骨骼也会接受检查。

| 作者在 Zipzi 中使用的功能 | 建议的首版行为 |
| --- | --- |
| 骨层级、局部平移／旋转／缩放／剪切、静态继承模式、刚性挂骨、逐顶点多骨权重 | 直接导出骨和网格。允许普通骨骼旋转及其动画。 |
| 独立 Mesh、普通 Part 分组、显式 Slot、默认／命名皮肤、附件切换、离散换序 | 给独立 Mesh 生成导出专用 Slot，保留已有 Slot 和皮肤占位符。支持能等价展开为 Spine 槽序的绘制组，以及能按附件着色和槽混合模式表达的静态外观。 |
| IK、路径、骨骼 Transform 和骨骼物理约束 | 首版导出可编辑的 Spine 约束及对应动画轨，保留求解顺序、目标和皮肤激活条件。 |
| 直接在时间轴打键的 Mesh deform、从 Spine 导入的附件 deform | 首版导出 Spine 附件的 deform 轨道，支持刚性和多骨加权 Mesh。独立 Mesh 使用导出时生成的 Slot 和皮肤条目。 |
| 有几何后代或其他导出对象依赖的 Warp、Cubism Rotation 变形器 | 阻止整次导出并列出依赖。静止在默认姿势、当前皮肤看不见，也执行同一规则。 |
| 参数关键形、BlendShape、Glue、Cubism 蒙版或反向蒙版、Offscreen 合成、参与求值的表情／Pose／Cubism 物理 | 作用到导出内容时阻止。检查也要覆盖参数直接驱动骨骼的情况。例如 `ParamAngleX → 头骨局部姿势` 没有经过 Warp，仍需要 Zipzi 的参数求值。[骨骼参数求值](../../crates/zipzi-core/src/evaluation/bones.rs) |
| 仅作组织的 Part、无消费者的参数、与导出内容无关的空变形器、编辑器锁定或临时隐藏 | 允许导出。报告可列出省略的创作对象，空参数本身不会使一个骨骼模型失去资格。 |

例如，头部有骨骼旋转动作，眼睛通过 Warp 眨眼。即使播放的待机动作只转头，只要眼睛属于这个角色，首版就要指出「眼睛 Mesh 的几何父级是 Warp『眨眼』」。如果另一条动作同时包含骨骼键和 Cubism 参数键，报告定位到动作和轨道，整条动作都要计入检查。骨骼模型上的未绑定草稿参数则可与导出共存。

## 从原生对象生成骨、槽和附件

1. **骨骼与坐标。** 按父骨在前的顺序建立稳定 ID 到导出索引的映射。优先保留已有单根骨。多条独立骨链、无骨骼的静态图层，或与运动根骨并存的模型空间背景，需要一个恒等根骨承载模型空间。这样角色移动时背景仍在原位。设置姿势取自文档，长度和局部坐标沿用原模型单位。
2. **独立 Mesh。** 每个独立 Mesh 生成一个 Slot 和默认皮肤条目，覆盖直接创作和导入时合并过 Slot 的模型。刚性 Mesh 使用几何父骨和骨局部顶点。加权 Mesh 按原顺序写每项影响的骨索引、骨局部绑定点和权重，包括零权重、超过四项的影响和同骨的多项绑定。树归属骨可用于放置 Slot，前提是换皮后的激活行为一致。已有 Slot 的刚性成员若另挂一根几何父骨，首版报告两根骨的冲突。临时生成的根骨、Slot 和附件名按文档 ID 确定，保留作者可供引擎查找的名字，同一命名范围内重名时定位到两个对象。[单 Mesh Slot 的实际合并规则](../../crates/zipzi-spine/src/merge_slots.rs) · [原生 Slot 与皮肤记录](../../crates/zipzi-contract/src/skeleton.rs)
3. **网格与皮肤。** 同一张映射表把稳定顶点 ID 编成连续索引，重排 UV、三角形和权重。写可编辑网格时将单一外轮廓排在顶点表前部，保留可用的手工边。缺少显式轮廓时从三角拓扑恢复，无法得到合适外轮廓时报告该 Mesh。按 `皮肤 + Slot + 占位符` 写条目，保留默认皮肤回退和空附件。导入的 Region 已经变成四点网格，能够重建矩形变换与 UV 时可写 region，编辑过的形状写 mesh。带时间线继承的链接附件及会改变默认回退的初始皮肤叠层，须先验证相应映射。[现有附件导入差异](spine-attachment-import.md) · [Spine 网格格式](https://esotericsoftware.com/spine-json-format#Attachments)
4. **动作。** 输出骨骼 FK 曲线、附件切换、绘制顺序、约束动画和附件 deform。骨骼的平移、旋转和剪切使用相对设置姿势的增量，缩放使用倍率。线性、阶梯和存有原始控制点的 Bézier 各按原插值写出。旧采样段和长于末键的动作需要检查整段曲线与时长，无法保留时定位到该动作。循环开关和跨动作混合由 Spine 宿主在播放时指定，发布报告记录循环、淡入淡出、帧率和原生时长，供引擎使用。Zipzi 重导时校验骨架文件指纹后恢复这些设置。旧报告缺少帧率和原生时长时，通过末键恢复循环周期。[原生骨骼曲线](../../crates/zipzi-contract/src/skeleton/animation.rs) · [Spine 播放与混合](https://esotericsoftware.com/spine-applying-animations)
5. **绘制顺序与外观。** 复用 Core 的绘制组和同优先级规则，把 Slot 优先级及独立 Mesh 优先级一起求成完整槽序，再编码相对设置顺序的偏移。空换序键恢复设置顺序。若换皮本身会改变并列次序，或同一 Slot 的不同附件需要不同混合模式，阻止导出并指出相关 Slot。[绘制次序求值](../../crates/zipzi-core/src/evaluation/drawing.rs)
6. **贴图。** 建议第一版让每张独立纹理占一个 atlas 页。例如 `skeleton.images` 指向 `images/`，附件路径为 `sleeve`，atlas 的同名区域占满 `images/sleeve.png`。编辑器与运行时由此可以共用同一份图片。使用文档捕获的非预乘 alpha 像素，atlas 声明 `pma: false`，整页 UV 只做一次 V 轴方向转换。检查实际采样方式、重复寻址和受引用的缺失图片。此方案会增加纹理切换，后续可将多张图紧凑打包，复用相同的附件名称和几何映射。[工程 Spine 贴图导入](../../crates/zipzi-project/src/spine.rs) · [Spine atlas 格式](https://esotericsoftware.com/spine-atlas-format)

## 约束和 Mesh deform 怎样写回 Spine

Zipzi 已保存 IK、Transform、Path 和 Physics 四类骨骼约束。导出时按文档中的求解顺序写入 Spine 4.3 的 `constraints` 数组。为动画和皮肤解析同一组约束引用，保证换皮后激活正确的约束。[Zipzi 约束记录](../../crates/zipzi-contract/src/skeleton/constraints.rs) · [Spine 4.3 官方 JSON 读取实现](https://github.com/EsotericSoftware/spine-runtimes/blob/b06b747d09a5dbc9bf0b0e5aae5be59e3e97e16c/spine-ts/spine-core/src/SkeletonJson.ts)

- **IK 和 Transform。** IK 写出受控骨链、目标骨、弯曲方向、柔度、拉伸和混合等设置及相应的键。骨骼 Transform 约束保留源骨、受控骨、变换空间、属性映射和混合轨。导入 Spine 后，作者移动手部 IK 目标，原骨链应当随之求解。[Zipzi 约束导入](../../crates/zipzi-spine/src/constraints.rs) · [Spine IK](https://esotericsoftware.com/spine-ik-constraints)
- **路径约束。** 写出目标 Slot，以及各皮肤在该 Slot 下提供的 path 附件。保留曲线控制点、可选权重、闭合与恒速设置、曲线长度和位置／间距／混合轨。路径槽参与换皮或附件切换时，约束跟随当时选中的路径。[Spine 路径约束](https://esotericsoftware.com/spine-path-constraints)
- **骨骼物理。** 写出受控骨、物理步频、参考尺度、惯性、强度、阻尼、质量、风力、重力和混合，以及已打键的通道和 reset 键。按文档中保存的约束轨写出导入时已展开的全局物理键。若模型还通过 Cubism 物理输出参数去驱动网格，预检定位到那条参数依赖。[Zipzi 物理轨导入](../../crates/zipzi-spine/src/clips.rs) · [Spine 物理约束](https://esotericsoftware.com/spine-physics-constraints)
- **Mesh deform。** 在对应动作的「皮肤 → Slot → 附件」下写 deform 键。刚性 Mesh 把稳定顶点 ID 映射到导出顶点的 XY 偏移，加权 Mesh 则按顶点及其影响项 ID 写出每项的骨局部 XY 偏移。若同一附件同时有导入的 deform 和后来编辑的键，按 Zipzi 的叠加结果生成目标轨道，并核对键间插值。若某段的两组位移曲线无法用 Spine 的单一插值等价表达，诊断标出该 Mesh、两条轨和时间段。[Zipzi 变形轨求值](../../crates/zipzi-animation/src/skeletal/deform.rs) · [Spine 4.3 附件时间线](https://github.com/EsotericSoftware/spine-runtimes/blob/b06b747d09a5dbc9bf0b0e5aae5be59e3e97e16c/spine-ts/spine-core/src/SkeletonJson.ts#L1129-L1190)

## 编辑器和导出器如何配合

打开「文件 → 导出 → Spine」时检查当前文档。报告一次列出所有阻断项，标明具体的 Cubism 求值依赖、无法等价编码的对象组合或缺失资源。每项给出原因码、对象或轨道 ID、依赖路径和处理建议，点击可以选中对象或动作轨道。例如「头部 / 左眼 Mesh 由 Warp『眨眼』变形。如果只需要睁眼和闭眼两种状态，可以改为在眼睛 Slot 上切换附件。」修改后重新检查，全部解决后才发布文件。

建议在 `zipzi-spine` 从冻结的 `DocumentState` 构建一次导出计划，同时得到名称／索引、纹理需求和兼容性诊断。预检与实际编码使用同一份映射。工程层增加 `TransferFormat::Spine`，从同一 `TransferSnapshot` 的 `ResourceView` 解析纹理，检查目标路径与导入源的冲突，再将准备好的整组文件发布到目标目录。Editor 和 SDK 共享这个入口。检查后文档发生编辑就为新快照重算。导出专用对象仅存在于计划里，这个方案无需升级 `.zipzi` 文档版本。[工程传输入口](../../crates/zipzi-project/src/transfer.rs)

## 第一个实现与验收

第一步建议导出一个弯肘动作。两根骨带动一个刚性手掌和一个独立的双骨加权袖口。再放一张模型空间的静止背景，给前后两层加换序键。一个版本在 Zipzi 从零制作，另外两个版本分别在导入时保留和合并 Slot。现有的 Slot 合并回归已在两种皮肤、三个时刻比较顶点、可见性、颜色和绘制顺序，本次复测通过，可作为导出前的原生基线。[合并与换皮回归](../../crates/zipzi-spine/tests/bones.rs)

已用手写的 4.3 JSON 和官方 TypeScript 运行时核对了袖口的一个顶点。前臂原点为 `(8, 0)`，根骨以 25% 影响绑定点 `(14, 4)`，前臂以 75% 影响绑定点 `(2, 4)`。设置姿势为 `(11, 4)`，前臂旋转 90° 后为 `(6.5, 2.5)`。将附件的 Slot 从根骨移到前臂，在两根骨都激活时得到相同结果。如果从设置姿势的合成顶点反推两份绑定点，静止画面完全一样，弯肘后却变为 `(5.75, 3.25)`。这组数字可直接作为导出器的回归断言。[仓库对照脚本](../../crates/zipzi-spine/tests/support/spine_skinning_oracle.mjs) · [本次对照的官方运行时](https://github.com/EsotericSoftware/spine-runtimes/tree/b06b747d09a5dbc9bf0b0e5aae5be59e3e97e16c)

| 验收场景 | 通过条件 |
| --- | --- |
| 运行时播放与编辑器导入 | 对照 Zipzi 与官方 4.3 运行时的设置姿势、键之间、切换键前／键上／键后的世界顶点、当前附件、绘制列表、动作时长和纹理朝向。用不对称贴图查出 UV 翻转。另在 Spine 的「Import Data」打开同一 JSON，确认贴图可见，骨、关键帧、网格及权重可以继续编辑。 |
| 骨骼约束 | 覆盖双骨 IK、切换皮肤中的加权路径，以及与 Transform、Physics 连用的有序约束。使用相同时间步连续播放，对比骨世界矩阵和物理 reset 键前后的状态。导入 Spine 后移动 IK 目标、编辑路径，受控骨应随之更新。[现有约束求值基线](../../crates/zipzi-sdk/tests/spine_fk.rs) |
| 时间轴 Mesh deform | 覆盖刚性和加权网格、独立 Mesh 补 Slot、稀疏顶点 ID 及导入后追加的 deform 键。对比设置姿势、键上和键间的世界顶点，在 Spine 编辑器确认轨道仍可编辑。同一网格叠加 Cubism 参数关键形时，诊断指向参数绑定。[现有网格动画基线](../../crates/zipzi-sdk/tests/mesh_deform_motion.rs) |
| 原生保存、重开及重复导出 | 改过的权重和骨名进入产物。对同一快照重复导出的名称与引用稳定。把产物重新导入 Zipzi 比较表现，允许合成 Slot 导致原生对象数变化。 |
| 不兼容模型与失败发布 | 分别加入有后代的 Warp、Cubism Rotation、直接驱动 Bone 的参数绑定和仅在备用皮肤／混合动作生效的依赖。诊断能跳到对象，之前成功导出的目录保持完整。再用只含空参数的模型验证可以通过。 |

实现可从弯肘样例起步。首版交付同时验收 IK、Transform、Path、Physics 和时间轴 Mesh deform 的正向导出。槽颜色轨、事件、序列帧、其他控制附件和链接时间线各自建立格式对照样例。如果以后需要交付含 Cubism 行为的指定动作，可另设计按动作烘焙，并单独评估采样误差、文件大小和运行时可调参数的损失。
