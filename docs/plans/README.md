# 计划索引

- **Python SDK 骨骼制作问题清单**（首轮 SDK 修复已完成）。记录批量保姿势绑定、多空间写键、Slot 换图、动作查询与网格生成在真实 PSD 和 Editor 主机上的验收结果。[问题清单与第一轮验收](python-sdk-skeletal-authoring.md)
- **骨骼轨道的贝塞尔曲线编辑**（待实施）。在时间轴编辑 Spine 控制点，保留原有播放结果，区分可编辑贝塞尔与旧采样折线。[设计与验收](bone-bezier-authoring.md)
- **骨骼约束的创建与编辑**（已实现）。覆盖四类约束的逐骨拾取、创建和参数编辑，路径绘制、物理试摆、求解顺序管理，以及 Animation 打键与验收。[编辑器交互方案](editor-skeletal-constraints.md)
- **Spine 附件、动画与资源的导入保真度**。记录 2026-11-26 的导入与保存重开对照，涵盖链接网格、物理轨道、事件音频和图集采样。[导入样例与差异](spine-attachment-import.md)
- **Spine 裁剪与 Cubism 蒙版**（渲染方案评估）。说明两种格式如何确定裁剪范围，以及 Spine 复用 GPU 蒙版前需要对照的像素结果、耗时和纹理内存。[裁剪语义与验证项](spine-cubism-clipping.md)

历史设计与实施记录见[计划归档](../archive/plans/)。
