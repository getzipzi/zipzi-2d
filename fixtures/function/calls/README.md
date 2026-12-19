# 函数调用与形态回归工程

下表保留四份样例的原始键、身份和采样结果。它们与嵌套眨眼样例都使用完整的 工程格式 v53。测试请另存副本。

| 工程 | 检查点 |
| --- | --- |
| [single](single-v53.zipzi) | blink-v48 升级副本。EyeOpen 从第 0 秒的 0 到第 1 秒的 1，首键 `fb363160-23dd-4658-95d0-297a8769cdab` |
| [shared](shared-v53.zipzi) | New Motion 和 Happy 的轨道引用 `curve/52011fd9-93bd-4e7b-8f53-43ba4bbb47dd`，各有本地键 ID。内容相同但未引用的旧定义 `curve/ef5c3417-5f5c-4028-bbc5-528af14cf994` 也要保留 |
| [cat](cat-v53.zipzi) | 小猫演示。Idle 和 Happy 在 0.8、1、1.2 秒的 EyeOpen 均为 1、0、1。Happy 有独立表情轨。34 个 Mesh 共用一份纹理 |
| [face](face-v53.zipzi) | Nose 的 X、Y 各有 −30、0、30 三个样本。两个输入 ID 分别以 0001、0002 结尾。右上角透明，其余点不透明。两个输入都为 +15 时透明度为 0.75 |
| [face-shared](face-shared-v53.zipzi) | Face 的 Opacity 与 Multiply R 共读同一列，供整组补键确认、取消与撤销测试使用。 |

## 迁移前的对照

2026-12-15 在上述版本上运行 `zipzi-project --test function_native`（18 项）、EditorCore integration 的 `function_bindings:: timeline:: ordinary_binding::`（122 项）、Editor 的 `headless_tests::ui_performance`（95 项，另有两项 GPU 导出测试默认跳过）。其中 `independent_curve_drag_previews_one_call_and_undo_restores_sharing` 检查连续预览、提交和单次撤销，其他控件重建和全窗通知沿用各自测试的计数断言。打开副本时历史为 (0, 0)。四份工程都由 function_native 比对两次保存重开后的图、源键、动作顺序和资源。

## 嵌套调用

[blink-v53.zipzi](blink-v53.zipzi) 由 SDK 的 `project_io::function_timeline::two_rates_one_motion_and_one_history_step` 生成。沿用小猫的纹理、眼部形态和两个动作实例，清空父动作轨道，新增 Blink 源动作。Lid 是独立的验收骨骼，画布上的眼睛开合由 EyeOpen 参数驱动。第 10 源帧对应 EyeOpen = 0 和 Lid = 18°。Happy 第 30、48 帧和 Idle 第 20 帧都取到该源帧。源动作还带有一条事件，父动作不会代发。

使用当前 SDK 修改共享源，再重开核对三次眨眼的时刻和 Lid 角度。示例只接受新路径。

```sh
work=$(mktemp -d)
cargo run --locked -p zipzi-sdk --example function_roundtrip -- fixtures/function/calls/blink-v53.zipzi "$work/edited.zipzi" edit-blink
cargo run --locked -p zipzi-sdk --example function_roundtrip -- "$work/edited.zipzi" "$work/reopened.zipzi"
```

Lid 变为 24°，三个闭眼位置不变。

## 属性拆列前的实测基线

在 macOS arm64、Rust 1.100.1 上，用 `38800c802` 加六项编辑修复复核。
可用该提交的 `fixtures/function/` 重建切换前全部 v53 输入。
`function_native::samples::v53_bilinear_face` 固定 16 个坐标下的四个顶点、启用状态、绘制顺序和七个外观分量。
`function_bindings` 16 项、`function_native` 51 项、`native_compatibility` 27 项、
EditorCore 的 `function_timeline` 38 项、Editor 的 `ui_performance::function` 58 项通过。

两项严格断言在切换前已失败。以下记录当时的观测值，根因与修复见[播放基线复核](../../../docs/archive/plans/function-property-system.md#实施记录)。

- `recorded_function_trajectories_and_two_reopens` 的 `hair sample 2` 是第 3 个样本，ParamX 实测 0.01666666753590107，原期望 0.01666666567325592。
- `spring_call_state_is_per_session_and_resets_once_before_integration` 在第 32 步读到重置后的求解步数 `state.steps` 为 2，原期望 1。重置键实际在第 31 步触发一次。
