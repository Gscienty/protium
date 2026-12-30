# Protium 渲染器设计

[架构总览](README.md) · [ECS](ecs.md) · [对象目录](script-render.md) · [源码依赖](modules.md)

首版采用单相机、正交投影、前向渲染、单采样和一盏可投影的方向光。目标画面是桥下行走的像素角色、投影到地面的树、点亮的路灯和半透明萤火虫。本文给出实现契约，Rust 和 WGSL 片段用于说明接口，仓库尚未锁定 wgpu 版本。

## 1. 从组件到像素

```mermaid
flowchart LR
    W[ECS World] --> E[render/extract]
    A[资产版本与动画帧] --> E
    F[view/fx 粒子池] --> E
    E --> R[RenderFrame]
    R --> B[render/batch]
    B --> U[gpu/upload]
    U --> P[passes]
    C[gpu/cache] --> P
    T[gpu/targets] --> P
    L[gpu/pipelines] --> P
    P --> S[提交与呈现]
```

| 数据 | 所有者及生命周期 | 变化时的处理 |
|---|---|---|
| MeshData、Material、Atlas | assets/store，跨实体共享 | 新版本发布后按版本重建 GPU 资源 |
| Transform、Sprite、Light 等组件 | sim/world，跟随实体 | 固定步写入，渲染只读 |
| 活粒子 | view/fx，按场景管理 | 消费发射请求、积分、回收，切场清空 |
| RenderFrame | app/runtime，一帧 | 清空数组并复用容量，提交完成前保留引用资源的租约 |
| DrawBatch 与打包数组 | gpu/renderer，每帧重建内容 | 按阶段和实例范围生成，禁止跨帧复用索引 |
| 纹理、缓冲、管线 | gpu/*，设备生命周期 | 调整尺寸只重建相关附件和绑定，设备丢失后全部重建 |

QuickJS 只修改获授权的组件和发射请求。Rust 在脚本批次和结构变更提交后提取数据。JS 不创建 GPU 资源，也不按粒子或绘制调用跨越 WASM 边界。

## 2. 组件与共享资源

文件格式、版本解析和上传生命周期见[资源管理设计](assets.md)。

### 2.1 Mesh、材质与实例

```rust
// assets/format.rs
struct MeshData {
    vertices: Vec<Vertex>, indices: Vec<u32>,
    parts: Vec<SubMesh>, local_bounds: Aabb,
}
struct SubMesh { indices: Range<u32>, material_slot: u16 }
enum AlphaMode { Opaque, Mask(f32), Blend, Additive }
struct Material {
    shader: AssetKey, albedo: AssetKey, tint: [f32; 4], alpha: AlphaMode,
    double_sided: bool, unlit: bool,
}

// sim/visual.rs
struct MeshInstance { mesh: AssetKey, materials: Vec<AssetKey> }
struct Visibility { enabled: bool, layers: u32 }
```

资源只保存局部空间顶点和索引。加载时检查三角形索引数量、顶点范围、子网格区间和材质槽。实体用 Transform 放置网格。石桥的桥面和栏杆共享顶点缓冲，按子网格分别选择不透明和镂空材质。重复树木只增加实例，不复制顶点。TileChunk 在建图时烘焙为静态网格，碰撞仍由 sim/terrain 维护。

变换矩阵按列存储，位置用模型矩阵，法线用线性部分的逆转置矩阵。零尺度实例跳过并计数。负行列式时翻转正面绕序或使用双面管线。网格包围盒用变换后的中心和线性矩阵绝对值乘半尺寸计算，保证旋转后仍包住模型。

### 2.2 Sprite 与 Billboard

```rust
enum Facing { Fixed, AroundY, CameraPlane }
struct Sprite {
    atlas: AssetKey, frame: FrameKey, facing: Facing,
    pixels_per_unit: f32, tint: [f32; 4], alpha: AlphaMode,
}
struct AtlasFrame {
    rect_px: [u32; 4],       // 左上角 x、y、裁剪宽、高
    pivot_px: [f32; 2],     // 原图左上角坐标系中的脚底锚点
    trim_origin: [u32; 2],  // 裁剪区域在原图中的左上角
}
```

脚本只填写 atlas 和 frame 时，默认 AroundY、32 px/unit、白色、Mask(0.5)。有 Animator 时按[动画系统](animation.md)输出的 AnimationPose 和相机方向确定帧，否则直接读取 Sprite.frame。提取阶段确定世界空间的 right 和 up。AroundY 的 up 固定为世界 Y，right 取镜头右轴的水平投影并归一化，退化时使用世界 X。CameraPlane 使用镜头两根轴，Fixed 使用实体旋转。

共享单位四边形的 q 从左上 (0,0) 到右下 (1,1)。设 p = pivot_px − trim_origin，s = 裁剪宽高，以下结果在 CPU 端折入实例矩阵，阴影与主画面共用。

```text
origin = feet - right * p.x / PPU + up * p.y / PPU
axisX  =  right * s.x / PPU
axisY  = -up    * s.y / PPU
world  = origin + q.x * axisX + q.y * axisY
uv     = (rect.xy + q * rect.zw) / atlas_size
```

角色用最近邻采样，首版图集禁用 mipmap，帧间保留扩展边。四边形关闭背面剔除。脚底相同但裁剪宽度不同的两帧切换时，脚不应滑动。剔除使用变换后的四角包围盒，不能只测脚底点。

### 2.3 Particle 与发射器

```rust
struct ParticleEmitter {
    effect: AssetKey, rate: f32, capacity: u32,
    seed: u32, playing: bool, space: SimulationSpace,
}
struct Particle {
    position: Vec3, velocity: Vec3, age: f32, lifetime: f32,
    size: f32, rotation: f32, color: [f32; 4],
}
```

Effect 资源定义图集、帧、初速度与寿命区间、重力、尺寸和颜色曲线、混合方式。每个发射器一个池，键含场景号和实体代数。固定步执行以下操作。

1. 更新存活粒子速度和位置，按 age / lifetime 采样曲线，交换移除到期项。
2. 累积 rate × dt，取整数发射数并留下小数。加上本步去重后的 burst 请求，超过容量丢弃新增部分并计数，不积压到下一步。
3. 用发射器种子和发射序号初始化粒子。世界空间模式只在出生时应用发射器变换，局部模式在提取时应用。首版移除发射器时释放整个池。
4. 每帧只提取可见粒子的中心、旋转、尺寸、颜色和 UV，转换成 CameraPlane 四边形。烟雾用预乘透明度，发光火花用加法，无需为每个粒子创建实体。

### 2.4 Light、Shadow 与环境

```rust
enum LightKind { Directional, Point { range: f32 }, Spot { range: f32, inner: f32, outer: f32 } }
struct Light { kind: LightKind, rgb: Vec3, intensity: f32 }
struct ShadowCaster { enabled: bool }
struct ShadowReceiver { enabled: bool }
struct ShadowSettings { resolution: u32, bias: i32, slope_bias: f32, normal_offset: f32 }
struct BlobShadow { radius: Vec2, opacity: f32, fade_height: f32 }
```

方向和位置取自 Transform。只给 intensity 时使用白色点光源，默认范围 6 格。首版选一盏主方向光和最多 8 盏局部灯，按相机距离排序，同距用实体号打破平局。环境光与雾参数来自场景。漫反射采用环境光加各灯的颜色、强度、距离衰减与 Lambert 项之积，主光项再乘阴影可见度。unlit 跳过灯光计算。

- 主光挂 ShadowSettings 才创建 ShadowView。以相机可见区域为接收范围，沿光线反向扩展投射搜索距离，拟合正交光源视锥。将光空间中心按阴影纹素世界尺寸取整，减轻镜头移动时的闪烁。
- ShadowCaster 决定进入光源列表，ShadowReceiver 决定主阶段是否采样阴影。默认实体网格投射并接收，混合材质不投射。精灵默认只接收，启用投射时沿用相机确定的四边形和 Mask 阈值，禁止朝光源重新转向。
- 主阶段将世界位置沿法线偏移后变到光源裁剪空间，透视除法后 UV 为 (0.5x+0.5, 0.5−0.5y)，深度用 z。超出有效范围视为全亮。用 LessEqual 比较采样，首版可取周围 3×3 样本均值。深度偏移在投射管线配置，避免过量偏移造成悬浮。
- BlobShadow 独立使用 Support 的接触点和法线生成贴地四边形，沿法线轻微抬起，按离地高度淡出。角色在桥上时只落在桥面。默认与角色真实投影二选一，防止重复压暗。

## 3. ECS 提取与快照契约

```rust
struct RenderFrame {
    camera: CameraView, environment: EnvironmentData, post: PostSettings,
    meshes: Vec<MeshInstanceData>, sprites: Vec<SpriteInstance>,
    particles: Vec<ParticleInstance>, blobs: Vec<BlobInstance>,
    lights: Vec<LightData>, main: Vec<ItemRef>,
    shadow_views: Vec<ShadowView>, ui: Vec<UiQuad>,
}
enum ItemRef { Mesh(u32), Sprite(u32), Particle(u32), Blob(u32) }
struct ShadowView { light_vp: Mat4, settings: ShadowSettingsData, casters: Vec<ItemRef> }
struct MeshInstanceData {
    model: Mat4, mesh: AssetVersion, part: u32, material: AssetVersion,
    receive_shadow: bool, sort_center: Vec3,
}
```

每个 ItemRef 指向同一快照内的数组下标。Mesh 按子网格生成记录。每项另带稳定排序标识、已解析的材质分类和渲染所需的资源版本，省略字段未在草图展开。快照无 World 借用、JS 对象或 wgpu 句柄。组件和快照即使同名也分属 sim/visual 与 render/frame。

| 数据源 | 必需查询或输入 | 生成结果 |
|---|---|---|
| 相机与环境 | 主相机、插值目标、场景参数 | CameraView、视锥、背景色、后处理配置 |
| 灯光 | Transform + Light，可选 ShadowSettings | LightData 和主光 ShadowView |
| 网格 | Transform + MeshInstance，可选 Visibility、投射与接收配置 | 每个可见子网格一个 MeshInstanceData |
| 精灵 | Transform + Sprite，可选 Animator | 脚底、轴、裁剪锚点、UV、色调、透明阈值 |
| 脚底阴影 | Transform + Support + BlobShadow | 贴地矩阵、衰减后的颜色 |
| 粒子 | view/fx 活粒子池 | 可见 ParticleInstance |
| UI | ui/layout 已排版列表 | 有序 UiQuad，保留屏幕裁剪区 |

```text
extract(world, assets, camera, fx, ui, alpha, out):
    清空 out，冻结本帧可见资源版本
    从同一插值时刻计算相机、灯光和光源视锥
    对每个启用的网格或精灵:
        插值前后世界位姿，解析材质、动画帧与保守包围盒
        main = 相机层匹配 && 相机视锥相交
        cast = 允许投射 && 光源层匹配 && 光源视锥相交
        若两者都为假则跳过
        对每个绘制部分:
            ref = 向对应实例数组追加一次
            若 main 则 out.main.push(ref)
            若 cast 且该部分可投射则 shadow.casters.push(ref)
    追加贴地阴影、粒子到主列表，复制 UI 顺序
```

相机和阴影列表独立，镜头外的树可以只出现在 casters。静态物件直接使用当前位姿，移动对象线性插值位置与缩放、球面插值旋转。首次出现或瞬移时前后相同。可选资源未驻留时使用默认纹理或跳过并计数，必要资源由切场屏障保障。提取过程不等待网络。

## 4. 批处理与 GPU 数据布局

### 4.1 从 ItemRef 到 DrawBatch

render/batch 只读快照，不访问 Device 或 World。按主列表和投射列表分别生成绘制项。批次键包括阶段、着色器变体、顶点布局、网格版本与子网格、材质绑定版本、剔除方式和混合模式。相同材质但不同索引区间不能合批。

- Shadow 和 Opaque 以批次键优先，相同键内可从近到远。Mask 和 Opaque 使用不同片元变体。
- Blend 把透明网格、粒子、BlobShadow 和透明精灵放入同一个序列，以中心沿相机前向的距离从远到近排序，同距按稳定标识排序。只合并相邻同键项。相交的透明大网格可能排序错误，首版要求按空间拆分。
- Overlay 保留 UI 提交顺序，只有图集、材质和裁剪区连续相同时合并。

```rust
struct DrawBatch {
    key: BatchKey, indices: Range<u32>, base_vertex: i32,
    instances: Range<u32>, scissor: Option<RectU32>,
}
```

按批次顺序把实例连续写入帧数组。一个对象进入主列表和阴影列表时，CPU 快照共享索引，GPU 数组允许重复打包以保持连续范围。绑定完整实例缓冲后，draw_indexed 使用全局 instances 区间，不能再按该区间偏移一次缓冲切片。

### 4.2 顶点输入和上传

首版共用一个顶点格式和一个实例格式，使用 TriangleList、Uint32 索引。精灵、粒子和脚底阴影共享四顶点六索引的单位平面。以下格式是顶点属性，不套用 uniform 的布局规则。

| 缓冲与步进 | location | 字节偏移 | 格式与内容 |
|---|---|---|---|
| slot 0，Vertex，步长 32 | 0 | 0 | Float32x3 位置 |
| 同上 | 1 | 12 | Float32x3 法线 |
| 同上 | 2 | 24 | Float32x2 UV |
| slot 1，Instance，步长 144 | 3–6 | 0、16、32、48 | 四个 Float32x4，模型矩阵列 |
| 同上 | 7–9 | 64、80、96 | 三个 Float32x4，xyz 为法线矩阵列，w 分别存阈值、接收阴影标志、自发光开关 |
| 同上 | 10 | 112 | Float32x4，UV 起点与跨度 |
| 同上 | 11 | 128 | Float32x4，线性 RGBA 色调 |

```rust
#[repr(C)]
struct InstanceGpu {
    model: [[f32; 4]; 4],
    normal_and_options: [[f32; 4]; 3],
    uv_origin_extent: [f32; 4],
    tint: [f32; 4],
}
const _: () = assert!(std::mem::size_of::<InstanceGpu>() == 144);
```

四边形的第三轴取非零法向，避免矩阵奇异。CPU 将材质与实例色调相乘后上传。静态顶点和索引在 cache 中按版本复用。实例缓冲使用 VERTEX | COPY_DST，容量不足时向上扩容，超过设备限制时拆页并重置页内范围。每页一次连续写入，避免逐实体调用 write_buffer。

相机和光源分别使用独立的 uniform 缓冲，禁止在同一提交前多次覆写同一地址来模拟不同阶段的常量。[wgpu Queue 的写入时序](https://docs.rs/wgpu/latest/wgpu/struct.Queue.html#method.write_buffer)说明这些传输会在下一次提交的命令前执行。首版不用动态偏移。

### 4.3 Bind Group 与管线缓存

| 管线族 | group 0 | group 1 | group 2 |
|---|---|---|---|
| Shadow | 光源 ViewUniform | Mask 使用颜色贴图与采样器 | 无 |
| Opaque / Blend | 相机 ViewUniform | 颜色贴图与采样器 | LightingUniform、阴影深度纹理、比较采样器 |
| Post | 输入颜色、采样器、世界深度、效果参数 | 可选泛光纹理 | 无 |
| Overlay | 屏幕尺寸与正交矩阵 | 字形或图片图集与采样器 | 无 |

组内按表中资源顺序从 binding 0 编号。ViewUniform 为列主序 view_proj、inv_view_proj 和 eye_time、viewport 两个 vec4，共 160 字节。LightingUniform 依次存 light_vp、主光方向与启用位、主光颜色与强度、环境色与灯数，再存 8 个局部灯。每灯用 4 个 vec4 表示位置与范围、颜色与强度、方向与外锥余弦、内锥余弦与类型等参数，总计 624 字节。计数和标志按 f32 编码，WGSL 显式转换。Rust 用数组和大小断言核对布局。

gpu/pipelines 按阶段、着色器入口与版本、布局标识、颜色及深度格式、采样数、混合、深度比较及写入、正面绕序、剔除和深度偏移缓存 RenderPipeline。图片 ID 和实体 ID 不入管线键。相同布局可复用绑定，资源版本、纹理视图或设备变化时重建对应 BindGroup。具体字段参照 [RenderPipelineDescriptor](https://docs.rs/wgpu/latest/wgpu/struct.RenderPipelineDescriptor.html)。

## 5. Render Pass 与附件

```mermaid
flowchart LR
    S[Shadow] -->|ShadowDepth| O[Opaque + Mask]
    S -->|ShadowDepth| B[Blend]
    O -->|WorldColor + WorldDepth| B
    B -->|WorldColor + WorldDepth| P[Post]
    P -->|Surface| U[Overlay]
    U --> Present
```

### 5.1 纹理分配

| 附件 | 建议格式与尺寸 | 用途与寿命 |
|---|---|---|
| ShadowDepth | Depth32Float，默认 1024² | 主光深度附件及比较采样，关闭时改绑已清为 1 的 1×1 默认深度图 |
| WorldColor | Rgba16Float，世界分辨率 | 线性场景颜色，检查附件、混合和采样能力，不满足则用 Rgba8Unorm 并禁用 HDR 泛光 |
| WorldDepth | Depth32Float，世界分辨率 | 世界深度测试和后处理深度读取 |
| PostA / PostB | 同世界颜色格式，按效果选尺寸 | 仅在效果启用时分配，泛光可用半分辨率 |
| Surface | 由表面能力选择，画布物理尺寸 | 每帧获取，最终合成与 UI 绘制后呈现 |

离屏纹理按需启用 RENDER_ATTACHMENT 和 TEXTURE_BINDING。所有阶段采样数为 1。颜色贴图按 sRGB 解码，法线和遮罩按线性数据读取。优先使用 sRGB 表面视图并输出线性值。若只能使用非 sRGB 输出，先在线性中间目标合成 UI，最后增加一次显式显示编码，避免双重转换。

### 5.2 每个阶段的状态

| 阶段 | 颜色操作 | 深度操作 | 绘制约束 |
|---|---|---|---|
| Shadow | 无颜色附件 | ShadowDepth 清 1，LessEqual，写入并保存 | 纯网格可仅用顶点阶段，Mask 需要片元裁剪。不能绑定正在写入的阴影图作为采样输入 |
| Opaque | WorldColor 清为背景色并保存 | WorldDepth 清 1，LessEqual，写入并保存 | 同一个 pass 内先实体再镂空，关闭颜色混合 |
| Blend | WorldColor 加载并保存 | 沿用 WorldDepth，LessEqual，关闭深度写入 | 只读深度附件可用 depth_ops: None，管线也须关闭深度写入。无透明项直接跳过 |
| Post | 清除输出附件，绘制全屏三角形并保存 | 无深度附件，按需采样 WorldDepth | 关闭效果时仍负责放大和输出。整数倍放大时先清留边，再设置视口 |
| Overlay | 加载最终颜色并保存 | 无 | 恢复全画布视口，按批次设置裁剪矩形，预乘混合 |

Shadow、Opaque、Blend、Overlay 各对应至多一个物理 pass，Post 是逻辑阶段，可编码多个物理 pass。例如泛光先 WorldColor → PostA 提亮，再 PostA → PostB 水平模糊、PostB → PostA 垂直模糊，最后 WorldColor + PostA → Surface。景深按逆投影重建视空间距离，排除 HUD。一个 pass 内不能同时采样和写入同一颜色子资源，切换管线不能解除冲突。参见 [WebGPU 资源使用范围](https://www.w3.org/TR/webgpu/#resource-usages) 和 [wgpu 深度附件](https://docs.rs/wgpu/latest/wgpu/struct.RenderPassDepthStencilAttachment.html)。

### 5.3 WGSL 共用逻辑

```wgsl
// Mask 片元入口与镂空阴影入口共用同一裁剪函数。
fn cutout(alpha: f32, cutoff: f32) {
    if (alpha < cutoff) { discard; }
}
// 输入为直通 alpha 的线性颜色，输出用于预乘混合。
fn premultiply(c: vec4<f32>) -> vec4<f32> {
    return vec4<f32>(c.rgb * c.a, c.a);
}
```

Mask 取贴图 alpha × tint.a，保留片元按不透明输出。Blend 的 RGB 使用 One 与 OneMinusSrcAlpha，alpha 同样使用 One 与 OneMinusSrcAlpha。加法火花的 RGB 使用 One 与 One，alpha 保留目标值。两者都只预乘一次。共享着色逻辑由 Rust 在创建 ShaderModule 前拼接公共 WGSL 和入口文件，主阶段和阴影阶段的图集 UV 与阈值必须一致。

## 6. Renderer 如何编码一帧

```text
prepare(store, required, budget)
    cache 上传必要资源，pipelines 预热变体，返回 PrepareReport（就绪、等待、失败）
draw(frame, store)
    如果画布为零或无法取帧，跳过绘图；有待提交上传时单独提交
    获取表面视图，检查尺寸、格式与设备代数
    batch.build(frame) → 阴影、不透明、透明、UI 四组列表
    cache 解析资源，pipelines 确保所需变体已创建
    upload 写入分离的相机、灯光、实例与 UI 缓冲
    创建一个 CommandEncoder
    如启用投影，shadow.encode(...)
    opaque.encode(...)
    如有透明项，blend.encode(...)
    post.encode(...)
    如有 UI，overlay.encode(...)
    如需手动显示编码，执行最后的转换
    queue.submit([encoder.finish()])，随后呈现并回传统计
```

每个 encode 在局部作用域内创建并结束 [RenderPass](https://docs.rs/wgpu/latest/wgpu/struct.RenderPass.html)。进入新 pass 时重新设置管线、绑定组和缓冲。遍历批次时仅切换变化的状态。渲染阶段只借用已准备好的资源，不在持有 pass 时扩容缓存。表面失效时重新配置，超时跳过，设备丢失时丢弃所有旧设备句柄并清空驻留集合。

## 7. 实现顺序与验收

| 步骤 | 要交付的功能 | 可验证结果 |
|---|---|---|
| B1 | 硬编码相机、网格、单位四边形、Opaque、直通 Post | 换绘制顺序后桥栏仍遮住角色，透明空隙透出背景 |
| B2 | ECS 提取、实例批次和上传 | 同材质 100 棵树且仅一个子网格，主阶段 1 个批次，实例数据 14,400 字节 |
| E | 动画帧、地面支撑、BlobShadow | 两张裁剪帧脚底位置一致，角色过桥时接触阴影不落到桥下 |
| F | UI 与屏幕裁剪 | 调整世界分辨率或开启景深后字形仍清晰 |
| G1 | 方向光、Shadow、局部灯 | 镜头外树木能投影，树叶镂空正确，关闭阴影不残留上一帧结果 |
| G2 | 粒子池与 Blend | 远处烟雾、透明水面、近处火花保持距离顺序，容量满后内存稳定 |
| G3 | 泛光、景深、设备恢复 | 逐项开关无附件冲突，缩放后无旧视图，重建设备后恢复资源 |

优先在原生单测覆盖包围盒、UV、实例布局、排序与批次区间。浏览器集成测试记录每阶段批次、实例数、上传字节、剔除数、缺失资源数和管线缓存命中。出现黑屏时按 ShadowDepth、WorldDepth、WorldColor、Post、Overlay 顺序检查，深度图先转换为可视灰度。
