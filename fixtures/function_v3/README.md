# Function v3 · v55 对照工程

工程由 `6f1b74fd4` 的产品代码生成。保留这些原件，改值时使用临时副本。播放时间表与文档分开保存。工程不含检查点或播放历史。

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

[时间表](cache.rs)调度两次 Cache、两次 Add 和一次手动输入。[测试程序](../../crates/zipzi-project/tests/function_v3.rs)逐帧检查轨迹，再单独验证去掉每项的影响、回拖、冷启动和两次重开。

| 数据 | 时间和列顺序 |
| --- | --- |
| [原始](hair.jsonl)、[改值](edited.jsonl) | 1–243 帧，60 Hz。每行依次为会话秒、X、Y、动作时钟列表（局部秒、循环编号、起点）、活动 Cache 数、活动 Add 数、事件、部件透明度、物理输入、粒子坐标、物理输出（原始值、写前、写后、限幅）、发梢坐标。两种队列各自只有一个合法 ID，逐帧校验每个 ID 和重复次数。首次物理步前观察值为空 |
| [联动](joy.jsonl) | 同列，X 换成 EyeOpen。0.5 秒 Joy 设为 1，1 秒回到 0。与移除应用、直接写入 EyeOpen 的会话比较。1–120 帧后跳到 37、92、60、120 帧，最后在 0.75 秒手动稳定化 |
| [串联](slider.jsonl) | 每行依次为是否反序、face 的 Mix、lid 和 tip 世界原点、通道覆盖、实际求解序列。检查 X 依次为 15、0、0、6.25 |

基线机为 Apple Silicon。debug 下独立连续运行 9 次的中位数约为首帧 139 µs、随后 60 帧 1.09 ms、冷跳 3.37 秒 1.75 ms、回拖再跳 266 µs。默认预算保留 3 个检查点，估算 41,602 字节，无淘汰，最后重放 23 步。耗时用于同机对比。测试不以墙钟设阈值。

[一次性录制器](../../crates/zipzi-project/tests/function_v3/record.rs)仅在显式运行被忽略的 `record_v55` 且指定全新目录 `ZIPZI_RECORD_V55` 时写文件。导入器会分配新 UUID。保留已提交的工程和轨迹配对，日常回归不重新录制。

## 交叉编辑

在阶段 0 提交上单独构建并保留 `zipzi-editor` 和 `function_roundtrip`。在待测提交上重新构建示例。下面用两份独立可执行文件交替保存，每次保存后重新打开并核对源数据。将 `edit-add` 替换为 `edit-physics`、`edit-pose` 可检查其他字段。Joy 和 Slider 副本分别使用 `edit-joy` 和 `edit-slider`。

```sh
cargo build --locked -p zipzi-sdk --example function_roundtrip
work=$(mktemp -d)
cp fixtures/function_v3/hair-v55.zipzi "$work/in.zipzi"
target/debug/examples/function_roundtrip "$work/in.zipzi" "$work/new.zipzi" edit-add
target/function-v3/v55/function_roundtrip "$work/new.zipzi" "$work/back.zipzi" edit-add
target/debug/examples/function_roundtrip "$work/back.zipzi" "$work/out.zipzi"
```
