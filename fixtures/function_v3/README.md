# Function v3 · v55 对照与 v56 双束工程

前三个 v55 工程由 `6f1b74fd4` 的产品代码生成。当前版本保存时统一写 v56。需要保留原件时，选择「另存升级副本」并指定新路径。播放时间表与文档分开保存。工程不含检查点或播放历史。

## 在编辑器中试用

- [发梢](hair-v55.zipzi)　打开 Cache，暂停在第 0 帧，选 Add。进入结果预览，定位到第 30 帧，X 应为 0.7。回到第 0 帧的编辑模式，在函数编辑器总览把 Add 行改成 0.4，结果预览第 30 帧的 X 变为 0.9，发梢随之偏移。退出预览后撤销，再看同一帧。重做后进入建模，在物理面板禁用 Probe，另存并重开。检查 Add、动作键和组开关。
- [Joy](joy-v55.zipzi)　沿用[联动小猫](../function_v2_5/README.md)的逆序应用。新增的 Probe 读 EyeOpen、写 ParamY。将 Joy 拉至 1，Smile 为 0.8，EyeOpen 为 0.6。EyeOpen 的输入改成 0.5 时结果为 0.3。
- [串联 Slider](slider-v55.zipzi)　由 [Spine 输入](slider.json) 导入。在约束面板选 face，将时间从 0.5 改成 0.25，pose 接收到的新时间将 lid 的世界 X 从 15 改为 12.5。该样例只含骨架。

## 从发梢查看来源

选中发梢，在属性面板打开「驱动来源与影响范围」。未播放时可查可能的写入者。结果预览中，菜单对应已呈现帧。物理子步和帧末插值各列一行，输入行显示求解器实际读取的值。第 30 帧的表情行应显示 Add 将 X 从 0.5 改为 0.7。选择这一行会离开只读结果，在暂停的 Cache 第 0 帧打开源条目。修改后点函数编辑器左上角的返回箭头，恢复之前的选区、播放时间和结果预览。选择物理行会显式进入 Setup。

Rust 可调用 `DocumentState::function_sources` 获取静态关系。在独立的 `MotionPreview` 上调用 `seek_with_trace` 可得到最后一个逻辑步的有序写入。编辑器从已显示请求的冻结输入独立回放，核对快照后才显示结果。若输入已过期，菜单显示原因。仅打开来源菜单时请求追踪。

Python Local 和 Connected 共享同一接口。下例的 `session` 已打开这份发梢工程。对 Draft 同样可以使用 `query`。返回的 `source` 是本次 `sources` 的下标，`activation` 是对应调度列表的下标，重复激活分别计数。多张表情由管理器统一混合，条目的 `weight` 与最终的 `manager_weight` 分开报告。

```python
import json
from zipzi import values as v
from zipzi.docs.recipes import read_all

mesh = "00000000-0000-4000-8000-000000000002"
uses = session.query(v.QueryFunctionSources(object=mesh)).value
motion = next(s["owner"] for s in uses if s["kind"] == "motion")
add = next(s["owner"] for s in uses if s["kind"] == "expression")
schedule = v.SampleInputAnimation(times=(1., 1.6), motions=((motion, 0.), (motion, 2.4)),
    expressions=((add, .2), (add, 1.5)), physics=True)
with session.samples(v.SampleRequest(input=schedule, function_target=mesh)) as job:
    job.wait()
    with job.blob() as blob:
        frames = json.loads(read_all(blob))["frames"]
trace = frames[1]["function_trace"]
for write in trace["contributions"]:
    print(trace["sources"][write["source"]]["record"], write)
```

## 回归与录制

从仓库根目录执行。第二条命令需要 macOS 和 Metal，真实窗口通过控件改值、撤销、重做、保存并重开临时副本。三张发梢截图依次对应编辑前、编辑后和撤销后。

```sh
cargo test --locked -p zipzi-project --test function_v3 -- --nocapture --test-threads=1
env -u ZIPZI_DEV_SESSION_DIR ZIPZI_SCREENSHOT_SCENE=function-v3 \
  ZIPZI_SCREENSHOT_DIR="$PWD/target/function-v3/shots" \
  cargo test --locked -p zipzi-editor --features test-support --test headless_screenshot
```

把第二条命令的 `ZIPZI_SCREENSHOT_SCENE` 分别改为 `function-v3-modeling` 和 `manual-mesh`，为每组指定不同的截图目录。前者在模型制作布局中打开动作面板并复查同一组操作。后者用[矩形样例](../../crates/zipzi-editor-core/tests/support/rectangle.rs)进入 Setup，插入和移动顶点、增删约束、撤销重做，最后保存并重开核对网格。对比 `manual-mesh-01-enter.png`、`manual-mesh-03-drag.png` 和 `manual-mesh-11-saved.png`。

[时间表](cache.rs)调度两次 Cache、两次 Add 和一次手动输入。[测试程序](../../crates/zipzi-project/tests/function_v3.rs)逐帧检查轨迹，再单独验证去掉每项的影响、回拖、冷启动和两次重开。

| 数据 | 时间和列顺序 |
| --- | --- |
| [原始](hair.jsonl)、[改值](edited.jsonl) | 1–243 帧，60 Hz。每行依次为会话秒、X、Y、动作时钟列表（局部秒、循环编号、起点）、活动 Cache 数、活动 Add 数、事件、部件透明度、物理输入、粒子坐标、物理输出（原始值、写前、写后、限幅）、发梢坐标。两种队列各自只有一个合法 ID，逐帧校验每个 ID 和重复次数。首次物理步前观察值为空 |
| [联动](joy.jsonl) | 同列，X 换成 EyeOpen。0.5 秒 Joy 设为 1，1 秒回到 0。与移除应用、直接写入 EyeOpen 的会话比较。1–120 帧后跳到 37、92、60、120 帧，最后在 0.75 秒手动稳定化 |
| [串联](slider.jsonl) | 每行依次为是否反序、face 的 Mix、lid 和 tip 世界原点、通道覆盖、实际求解序列。检查 X 依次为 15、0、0、6.25 |

基线机为 Apple Silicon。debug 下独立连续运行 9 次的中位数约为首帧 139 µs、随后 60 帧 1.09 ms、冷跳 3.37 秒 1.75 ms、回拖再跳 266 µs。默认预算保留 3 个检查点，估算 41,602 字节，无淘汰，最后重放 23 步。耗时用于同机对比。测试不以墙钟设阈值。

阶段 8 同机独立运行 `cargo test --locked -p zipzi-project --test function_v3 playback_costs -- --nocapture`，中位数依次约为 99 µs、893 µs、1.48 ms、217 µs。保留的 3 个检查点共 41,914 字节，增加 312 字节，包含调用计数等回放状态。无淘汰，仍只重放 23 步。

[一次性录制器](../../crates/zipzi-project/tests/function_v3/record.rs)只在阶段 0 的提交 `645266b28` 使用。显式运行被忽略的 `record_v55` 且指定全新目录 `ZIPZI_RECORD_V55` 时写文件。导入器会分配新 UUID。保留已提交的工程和轨迹配对，日常回归不重新录制。

## 复查 v55 交叉编辑

这段演练使用两个历史构建。分别从 `645266b28` 和 `3b6c7483d` 构建 `cargo build --locked -p zipzi-sdk --example function_roundtrip`，将生成的示例分别保存在下列 `old` 和 `b` 的位置。`edit-add` 可换成 `edit-physics` 或 `edit-pose`。Joy 和 Slider 副本分别使用 `edit-joy` 和 `edit-slider`。每次都应显示 `v55 -> v55`。

```sh
work=$(mktemp -d)
old=target/function-v3/v55/function_roundtrip
b=target/function-v3/v56-b/function_roundtrip
cp fixtures/function_v3/hair-v55.zipzi "$work/in.zipzi"
"$b" "$work/in.zipzi" "$work/new.zipzi" edit-add
"$old" "$work/new.zipzi" "$work/back.zipzi" edit-add
"$b" "$work/back.zipzi" "$work/out.zipzi"
```

## v56 双束与回退演练

[双束工程](strands-v56.zipzi)由下方的 `share` 操作从发梢副本生成。Probe 读 ParamX，一次求解写入 ParamY 和 LeftClip。Right 读 HeadY，写入 RightTip。两组引用同一套配置，保留不同的输入行、节点和输出 ID。表情 Add 激活时从 0.2 开始，2 秒时到达 0.6。

- 建模时打开物理，选 Right。属性面板列出共用设置的组和锁定状态。改第二个节点的移动性，两边同步更新。选“仅此处独立”后可以单独改右束。在输入和节点数量一致的组上，可选用另一组的设置。
- 打开 Cache，选中 Add，在暂停的第 0 帧点表情行的 ƒ(t)。输入 `0.5=0.3 2=0.8`。第一个数字是激活后的秒数。行内数值控制第 0 秒，清空后续键可恢复常量。直接采样将 `time` 传给表情根，队列在播放时负责淡化。
- Python 的 `CommandFunction` 接受 `FunctionEditSharePhysics`、`FunctionEditIndependentPhysics` 和 `FunctionEditExpressionCurve`。独立和属性变更可放入同一次操作，撤销一次即可恢复共享。[Local 和 Connected 的可运行例子](../../crates/zipzi-python/tests/test_kernel.py)见 `test_stage_shared_uses_and_activation_curve`。
- 同时复制多个物理组会保留所选组之间的共享。单独复制一组会得到独立配置。导出 physics3 前，在副本里独立各组。exp3 只能保存常量，动态贡献会阻止导出。

回退使用修订后的构建 A。原始 `dbf98c75b` 在多组 Pose 带链接时会读错顺序。下列步骤包含该修复、共享配置的 physics3 导出检查和编辑时刻的表情预览修复。可在仓库根目录重建独立的 A。构建产物仅保存在本机。

```sh
out="$PWD/target/function-v3/v56-a-patched"
mkdir -p "$out"
source_dir=$(mktemp -d)
git archive dbf98c75b | tar -x -C "$source_dir"
git diff dbf98c75b 02a91b145 -- \
  crates/zipzi-project/src/codec/functions/stages.rs \
  crates/zipzi-project/src/physics.rs \
  crates/zipzi-animation/src/motion_editing_preview.rs | patch -s -d "$source_dir" -p1
(
  cd "$source_dir" || exit 1
  cargo build --locked -p zipzi-sdk --example function_roundtrip
  env -u ZIPZI_DEV_SESSION_DIR cargo build --locked -p zipzi-editor
  cp target/debug/examples/function_roundtrip target/debug/zipzi-editor "$out/"
)
```

本机修订版 A 的 SHA-256 校验值如下。调试构建含绝对路径，其他目录构建的二进制可能有不同的哈希。

```text
2a36085ac00e22a4bcf6e728170ee71157270b254ce1472abc82f5c231ddd450  function_roundtrip
6b3c6bfc9bcb02c0829203ee30f53d1ff59cd3136013f4db221e81ed41e9fe41  zipzi-editor
```

A 默认写 v55，另存升级副本和打开 v56 后写 v56。A 的物理和表情原有入口可以继续改共享配置及曲线首值。构建 B 和后续版本开放创建。在当前版本也可直接对 `original.zipzi` 执行 `share`，另存为新的 v56 文件。以下步骤已在本机演练。每一步都会重开并核对图和注册项，`detach` 还会验证 120 帧 X 脉冲只影响左束、第二个输出不增加积分、独立修改不改变左束轨迹以及一次撤销和重做。

```sh
cargo build --locked -p zipzi-sdk --example function_roundtrip
work=$(mktemp -d)
a=target/function-v3/v56-a-patched/function_roundtrip
b=target/debug/examples/function_roundtrip
cp fixtures/function_v3/hair-v55.zipzi "$work/original.zipzi"
"$a" "$work/original.zipzi" "$work/plain.zipzi" edit-add
"$a" "$work/original.zipzi" "$work/upgrade.zipzi" upgrade
"$b" "$work/upgrade.zipzi" "$work/shared.zipzi" share
"$a" "$work/shared.zipzi" "$work/tuned.zipzi" edit-shared
"$a" "$work/tuned.zipzi" "$work/curve.zipzi" edit-add
"$b" "$work/curve.zipzi" "$work/detached.zipzi" detach
"$b" "$work/detached.zipzi" "$work/reopened.zipzi" verify
"$a" "$work/reopened.zipzi" "$work/back-to-a.zipzi"
"$b" "$work/back-to-a.zipzi" "$work/again.zipzi" verify
cmp "$work/original.zipzi" fixtures/function_v3/hair-v55.zipzi
```

修订后的 A 也通过了真实 Editor 宿主的升级副本、来源追踪和 Slider 测试。重建后可以从仓库根目录直接验证，使用 A 自带的测试和当前 Python 客户端。

```sh
env -u ZIPZI_DEV_SESSION_DIR ZIPZI_KERNEL_EDITOR_HOST="$out/zipzi-editor" \
  ./tools/dev-python "$source_dir/crates/zipzi-python/tests/test_kernel.py" -v \
  ConnectedLifecycle.test_stage_upgrade_copy_preserves_original_and_history \
  ConnectedLifecycle.test_function_sources_and_repeated_activation_trace \
  ConnectedLifecycle.test_slider_step_source_and_consumption
```

仅支持 v55 的程序请使用保留的原件。跨版本演练和 Editor 打开文件时都使用副本，避免覆盖原件或写入相邻锁文件。
