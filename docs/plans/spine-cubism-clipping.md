# Spine 裁剪与 Cubism 蒙版

Zipzi 目前用 CPU 三角形裁切实现 Spine clipping，用 GPU 蒙版纹理实现 Cubism 蒙版。可以评估让 Spine 复用 GPU 蒙版的渲染流程，同时保留两个格式各自的文档记录和每帧求值规则。

## 两种语义

- **Spine** 的裁剪附件是一个可随骨骼权重和 deform 动画变化的多边形。当前绘制顺序决定哪些附件受影响。范围从裁剪槽延续到结束槽，包含结束槽，空槽也能结束裁剪。Zipzi 求值后将轮廓和受影响对象交给渲染器，裁出的新顶点只进入渲染快照。 [Spine 手册](https://esotericsoftware.com/spine-clipping) · [槽位求值](../../crates/zipzi-core/src/skeleton/rig.rs#L867) · [三角形裁切](../../crates/zipzi-render/src/polygon_clip.rs#L5)
- **Cubism** 由每个被裁剪的 ArtMesh 引用一个或多个蒙版 ArtMesh。纹理的 Alpha 决定保留比例，半透明边缘也会传到被裁剪对象。Zipzi 以网格为输入生成蒙版纹理，再在绘制时采样。 [Cubism 手册](https://docs.live2d.com/en/cubism-editor-manual/clipping-mask/) · [蒙版计划](../../crates/zipzi-render/src/scene.rs#L61) · [Alpha 采样](../../crates/zipzi-render-shaders/src/zipzi.wgsl#L49)

## 复用方案与待验证问题

把求值后的 Spine 多边形栅格化成实心蒙版，绑定给当帧受裁剪的对象，复用 GPU 蒙版纹理、采样和合成。Cubism 继续用 ArtMesh 贴图的 Alpha 生成蒙版。两种格式的导入、保存和导出沿用各自的记录。

- 对照现有 CPU 裁剪和官方运行时的像素结果，覆盖凹多边形、反向裁剪、缩放和细边缘。GPU 蒙版的分辨率及采样会影响边缘覆盖。
- 检查换皮、附件切换、动画换序和空结束槽，确认每帧受影响对象一致。用半透明 Cubism 蒙版检查共用渲染后的 Alpha。
- 用同一批动态裁剪样本比较 CPU 裁切时间、GPU 蒙版耗时和纹理内存，再决定是否切换 Spine 的渲染路径。
