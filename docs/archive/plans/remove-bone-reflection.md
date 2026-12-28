# 移除 Bone 的独立 X/Y 镜像

**已实施。** 删除 Bone 的两个镜像开关，从工程数据、求值器、编辑器和 SDK 同步移除。导入 Live2D 模型时，只要有一个 Rotation Deformer 在任一普通关键形上启用 X 或 Y 镜像，就拒绝整份模型。普通 Rotation 继续导入为零长度 Bone。

本地 Nizima 下载集共读取 9,970 份 MOC3，按文件内容去重后为 9,794 份。其中 9,389 份包含 164,499 个 Rotation，共 1,224,395 个普通关键形，X 和 Y 镜像均为零。统计包括可读取的 ZIP 内模型，未读取 7 个加密的 avatar 包。这个样本支持缩小功能范围，不能保证其他文件也没有镜像。

## 删除范围

| 位置 | 改动 |
| --- | --- |
| [骨骼姿势](../../../crates/zipzi-contract/src/skeleton.rs)与[动画通道](../../../crates/zipzi-contract/src/skeleton/animation.rs) | 删除 `BoneLocal.reflect_x/y`、`BoneChannel::ReflectX/Y` 和骨骼专用离散分支。16 个通道减为 14 个，保留位置 X/Y、旋转、缩放 X/Y、剪切 X/Y 和七个外观分量。原形快照同步使用精简后的姿势 |
| [采样表](../../../crates/zipzi-contract/src/function/table.rs)、[形状编辑](../../../crates/zipzi-contract/src/function/shape.rs)和[属性](../../../crates/zipzi-contract/src/function/property.rs) | 删除 `Column::Reflection`、`ShapeValue::Reflection` 和 `is_reflection()`。清理镜像专用端口、键值校验、阶梯限制、表格编辑、缓存和内存统计。保留约束、附件等对象的离散选择 |
| [FK](../../../crates/zipzi-eval/src/lib.rs)、[方向继承](../../../crates/zipzi-eval/src/direction.rs)和[反解](../../../crates/zipzi-eval/src/authoring.rs) | 删除额外的轴取反、缓存比较和反解补偿。清理 Core 的分组、换父与 Slider 中对两个开关的检查，以及 Animation 和独立播放器的镜像采样、混合与时间映射分支 |
| [编辑器](../../../crates/zipzi-editor-core/src/property/bone.rs)与[画布补键](../../../crates/zipzi-editor-core/src/authoring/canvas_keys.rs) | 删除属性开关、时间轴行、图标、专属报错及中英日文案。动画画布 K 显式使用七个变换通道，避免用 `ALL` 顺带创建七条外观轨。参数表和显式选行仍能编辑外观 |
| [SDK 曲线](../../../crates/zipzi-sdk/src/motion_curve.rs)、[Python](../../../crates/zipzi-python/README.md)与[播放包](../../../crates/zipzi-rust/src/wire.rs) | 同步更新 Rust 调用者、Runtime、二进制契约、Python 类型和文档。清理镜像专用批处理与校验。用新契约重建测试播放包，旧签名按现有规则提示重新导出，防止枚举错读 |

**保留有符号缩放。** 普通骨骼仍可通过负缩放翻转。保持 Direction 的带符号等比继承、现有缩放限幅、Spine 的反射继承选项、IK 弯曲方向和矩阵行列式判断。Warp 与 Mesh 允许几何翻转。物理 `Reflect`、光标反向、蒙版反转、画布和纹理坐标转换均不变。

不增加隐藏标志、旧 SDK 别名、兼容求值器或替代镜像通道。不尝试将导入的开关烘焙到缩放、旋转或剪切。简单折算可能让参数中点缩到零，也可能在父矩阵相同的情况下改变子骨方向。

## Live2D 文件边界

1. 在 [MOC3 检查器](../../../crates/zipzi-moc3/src/inspector.rs)完成结构和范围校验后，按 Rotation 的普通关键形窗口读取 `ROTATION_KEY_SRC_REFLECT_X`、`ROTATION_KEY_SRC_REFLECT_Y`。任一轴非零即命中。检查无参数的单个姿势、非默认格点、隐藏和禁用对象。只检查 Rotation 声明的普通窗口，跳过填充和仅用于 BlendShape 增量的行。保留损坏文件原有错误。
2. 复用 `UnsupportedFeature`，类别为 `rotation_reflection`。计数按命中的 Rotation 去重，详情给出首个对象的标识或索引、关键形序号和轴。`inspect_moc3_safety` 仍可返回检查报告，`inspect_moc3` 和导入入口返回 `UNSUPPORTED_FEATURE`。示例提示为“无法导入。旋转变形器 RotHead 的第 3 个关键形启用了 X 镜像。请在源模型中关闭镜像后重新导出。”
3. 裸 MOC3 和 Model3 共用此判定。公开的 [decode_moc3](../../../crates/zipzi-moc3/src/decoder.rs) 会[重新检查输入字节](../../../crates/zipzi-moc3/src/decoder/context.rs)，同样要执行拒绝判定，不能依赖调用者传入的报告。Editor 和 SDK 透传同一错误。失败时不发布部分文档、不替换当前工程、不写回源文件。
4. 从[解码](../../../crates/zipzi-moc3/src/decoder/transforms.rs)移除向 Bone 写入镜像的逻辑。[编码](../../../crates/zipzi-moc3/src/encoder/transforms.rs)保留 MOC3 规定的两个字段，与 [BlendShape 编码](../../../crates/zipzi-moc3/src/encoder/blendshapes.rs)一样固定写零。保持现有等比缩放、剪切和采样可表达性检查。Spine 直接读写原有有符号缩放，不从矩阵推导镜像位。

## 原生工程

**兼容性取舍。** 本方案把同一拒绝规则用于打开含实际镜像的 `.zipzi`。这是对[仓库原生工程兼容要求](../../../AGENTS.md)的明确例外，影响以前从 Live2D 导入后保存的工程，也影响手工写过 Bone 镜像的工程。实施时在[格式说明](../../../crates/zipzi-project/FORMAT.md)和发布说明中写明。拒绝时指出对象和数据位置，原文件保持不变。

| 输入 | 打开和保存规则 |
| --- | --- |
| v22、v23、v24、v47、v48 | 只在[旧几何解码](../../../crates/zipzi-project/src/codec/legacy_geometry.rs)读取 Rotation 姿势、参数关键形和保存的原形中的旧标志。任一为真则拒绝。全关时按原路径打开并保存成当前格式 |
| v53 | 按发布版格式读取独立的 Rotation。检查初始姿势、原形和参数格点，拒绝所有镜像属性目标，包括恒零常量、全零动作轨和未使用的模板。误标为 v53 的开发版统一 Bone 布局不再支持 |
| v54 | 统一 Bone 使用 14 个属性。初始姿势和原形不允许出现镜像字段。工程只写出 v54，保留普通曲线及其共享关系、键别名、淡入淡出和扩展字段 |
| 含有效镜像的工程 | Setup、原形、任一格点或动作键启用镜像时拒绝。自定义函数驱动的镜像一律拒绝。按类型与引用判断，不按 JSON 文本搜索，不因某处全关而覆盖另一处启用的记录 |

旧字段只允许出现在文件读写边界和对应测试中。禁止依靠反序列化默认忽略未知字段来打开会丢失姿势的工程。无需为未发行的中间版本另写迁移，也不保留第二套工程格式。

## 实施顺序与验收

1. **先固定文件行为。** 从无镜像的最小 MOC3 复制字节，分别设置 X、Y、双轴和仅末格启用，覆盖两个导入入口、直接解码、诊断内容和失败后当前工程不变。导出正常模型，逐行确认两个字段全零并重新导入。无需私有模型参与 CI。
2. **一次切换内部接口和调用者。** 更新上表涉及的契约、宿主、测试、示例、基准和生成物。将[双轴重组测试](../../../crates/zipzi-moc3/tests/moc3_tests.rs)中的镜像列换为可独立编辑的旋转角，保留两种父级顺序、键间比较和组合数预算覆盖。将[历史混合工程测试](../../../crates/zipzi-project/tests/native_compatibility.rs)拆成正常往返和独立的镜像拒绝样例。
3. **验证保留行为。** 支持的六个历史版本和当前格式逐一打开、保存为当前格式、重开。覆盖旧版 Rotation 迁移、非默认关键形启用、共享表、负缩放、Spine 继承、物理反向、K 补键与撤销。对照 Core、SDK 和独立播放器的 14 个 Bone 属性及 8 个 Warp 属性。确认 SDK 生成结果不再暴露旧字段或枚举。

从仓库根目录按改动选择验证入口。

```sh
cargo test --locked -p zipzi-moc3 --test safety_tests --test import_tests --test moc3_tests
cargo test --locked -p zipzi-project --test native_compatibility --test function_native
cargo test --locked -p zipzi-contract
cargo test --locked -p zipzi-eval --lib
cargo test --locked -p zipzi-core --test transform_tests --test skeletal_rig
cargo test --locked -p zipzi-spine --test bones
cargo test --locked -p zipzi-rust --features sdk --test shared_kernel
env -u ZIPZI_DEV_SESSION_DIR cargo test --locked -p zipzi-editor-core --test integration -- keyboard:: timeline::bone_authoring::
uv run --locked python crates/zipzi-python/tools/generate.py --check
uv run --locked python tools/test_tools.py -p test_python_codegen.py
./tools/test-sdk.sh python
```
