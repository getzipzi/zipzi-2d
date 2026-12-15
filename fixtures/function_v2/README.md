# Function v2 回归工程

下表四份自带纹理的 ZIP 容器由 `8f6d235a` 的 ProjectIo 保存，文档版本固定为 53。测试应另存副本，不能用新写入器覆盖原件。

| 工程 | 检查点 |
| --- | --- |
| [single](single-v53.zipzi) | v1 的 blink-v48 升级副本。EyeOpen 从第 0 秒的 0 到第 1 秒的 1，首键 `fb363160-23dd-4658-95d0-297a8769cdab` |
| [shared](shared-v53.zipzi) | New Motion 和 Happy 的轨道引用 `curve/52011fd9-93bd-4e7b-8f53-43ba4bbb47dd`，各有本地键 ID。内容相同但未引用的旧定义 `curve/ef5c3417-5f5c-4028-bbc5-528af14cf994` 也要保留 |
| [cat](cat-v53.zipzi) | v1 小猫演示。Idle 和 Happy 在 0.8、1、1.2 秒的 EyeOpen 均为 1、0、1。Happy 有独立表情轨。34 个 Mesh 共用一份纹理 |
| [face](face-v53.zipzi) | Nose 的 X、Y 各有 −30、0、30 三个样本。两个输入 ID 分别以 0001、0002 结尾。右上角透明，其余点不透明。两个输入都为 +15 时透明度为 0.75 |

## 迁移前的对照

2026-12-15 在上述版本上运行 `zipzi-project --test function_native`（18 项）、EditorCore integration 的 `function_v1:: timeline:: ordinary_binding::`（122 项）、Editor 的 `headless_tests::ui_performance`（95 项，另有两项 GPU 导出测试默认跳过）。其中 `independent_curve_drag_previews_one_call_and_undo_restores_sharing` 检查连续预览、提交和单次撤销，其他控件重建和全窗通知沿用各自测试的计数断言。打开副本时历史为 (0, 0)。四份工程都由 function_native 比对两次保存重开后的图、源键、动作顺序和资源。

## v54 嵌套调用

[blink-v54.zipzi](blink-v54.zipzi) 由 SDK 的 `project_io::function_v2::two_rates_one_motion_and_one_history_step` 生成。沿用小猫的纹理、眼部形态和两个动作实例，清空父动作轨道，新增 Blink 源动作。Lid 是独立的验收骨骼，画布上的眼睛开合由 EyeOpen 参数驱动。第 10 源帧对应 EyeOpen = 0 和 Lid = 18°。Happy 第 30、48 帧和 Idle 第 20 帧都取到该源帧。源动作还带有一条事件，父动作不会代发。

回退演练使用 `0e1c0e67` 的读写器。它能读写这份嵌套样例，默认把未升级的工程保存为 v53。先在该提交编译并保留可执行文件，再在当前提交生成新工程。示例程序只接受不存在的输出路径。

```sh
# 在单独的 0e1c0e67 检出目录编译
cargo build --locked -p zipzi-sdk --example function_roundtrip
mkdir -p target/function-v2/rollback
cp -n target/debug/examples/function_roundtrip target/function-v2/rollback/reader
target/function-v2/rollback/reader fixtures/function_v2/cat-v53.zipzi target/function-v2/rollback/v53.zipzi
target/function-v2/rollback/reader fixtures/function_v2/blink-v54.zipzi target/function-v2/rollback/v54.zipzi edit-blink
```

两份结果都应保持输入版本。第二份的 Lid 变为 24°，三个闭眼位置不变。切回当前版本，将上一步的目录传给下列命令。当前版本的两个输出都应为 v54。

```sh
cargo run --locked -p zipzi-sdk --example function_roundtrip -- "$rollback/v54.zipzi" "$rollback/reopened.zipzi"
cargo run --locked -p zipzi-sdk --example function_roundtrip -- "$rollback/v53.zipzi" "$rollback/upgraded.zipzi"
```
