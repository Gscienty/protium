# 资源管理设计

[总览](README.md) · [模块表](modules.md) · [运行时装配](integration.md) · [渲染器](renderer.md) · [示例清单](examples/assets.json) · [依赖测试](examples/check-assets.py)

本设计面向浏览器主线程上的 Rust WASM 和 wgpu。首版采用构建时生成的清单、运行时按场景请求、CPU 与 GPU 两套缓存。示例文件名和预算是设计参数，清单引用的图片、网格和着色器没有随示例提供。

## 1. 模块分工及数据流

```mermaid
flowchart LR
    Scene[scene/switch] -->|场景名| Loader[assets/load]
    Loader -->|FetchRequest| Web[web/fetch]
    Web -->|邮箱 FetchResult| Loader
    Loader -->|字节| Decode[assets/decode]
    Decode -->|Payload| Loader
    Loader -->|发布版本| Store[assets/store]
    Store -->|只读数据| Build[scene/build]
    Store -->|纹理与网格| Cache[gpu/cache]
    Store -->|WGSL 与布局| Pipelines[gpu/pipelines]
    Cache --> Renderer[gpu/renderer]
    Pipelines --> Renderer
    Renderer -->|准备结果经 web/start 返回| Scene
```

箭头表示数据流。模块依赖以[源码表](modules.md)为准。Loader 不持有浏览器 Promise，Store 不持有 GPU 对象，Renderer 不触发下载。web/start 负责在帧边界传递消息。场景是否可以切换由 scene/switch 决定。

| 文件 | 持有状态 | 主要操作 |
|---|---|---|
| assets/format.rs | 清单、文件结构、解码后类型 | 约定 schema、引用角色和资源种类 |
| assets/load.rs | 正反向依赖图、等待者、在途请求、重试与解码队列 | plan、request、ingest、pump、cancel |
| assets/decode.rs | 单次解码临时数据 | decode、validate，返回带路径的错误 |
| assets/store.rs | 名称索引、槽位、版本、CPU 数据、租约与使用时间 | retain、stage、publish、get、release、evict |
| web/fetch.rs | RequestId 到 AbortController 的映射 | dispatch、abort、投递完成消息 |
| gpu/cache.rs | 网格、纹理、采样器、绑定组、上传进度 | enqueue、upload_slice、evict |
| gpu/pipelines.rs | ShaderModule、布局与管线变体 | validate、prepare_variant、invalidate |
| gpu/renderer.rs | 设备代数、本帧预算、准备结果 | prepare 组织上传、材质绑定和管线预热 |

## 2. 身份、版本与所有权

```rust
struct AssetKey { slot: u32, generation: u32 }
struct Handle<T> { key: AssetKey, marker: PhantomData<T> }
struct AssetVersion { key: AssetKey, revision: u64 }
struct AssetLease { id: LeaseId, members: Vec<AssetVersion> }
struct Entry {
    kind: AssetKind, source: Source, deps: Vec<AssetVersion>,
    payload: Option<Payload>, pins: u32, cpu_bytes: usize, last_used: u64,
}
enum Payload {
    Mesh(MeshData), Material(Material), Texture(ImageData), Shader(ShaderSource),
    SpriteAtlas(AtlasDef), Animation(Animation), CombatSet(CombatSet), Map(MapDef), ParticleEffect(EffectDef),
    Scene(SceneDef), Prefab(PrefabDef), Chunk(ChunkDef), TileSet(TileSet),
    Script(String), Audio(Vec<u8>),
}
```

- **逻辑名**如 hero_walk 写入地图和脚本。清单 build 内唯一，URL 相对清单地址解析。图集帧名如 walk_0 只在图集内部唯一。
- **AssetKey** 标识槽位，释放整个槽位后递增 generation。类型化 Handle 是非拥有引用，Store 查询时同时校验类型、范围和代数。禁止将运行时槽位写入存档。
- **AssetVersion** 固定一次内容及其依赖版本。新纹理替换旧纹理时，依赖它的材质、图集也生成新 revision，即使 JSON 未变。旧帧继续引用旧版本。仅清理 CPU 像素不会改变 revision。
- **AssetLease** 持有一次请求的去重闭包。分配版本后先增加 pins 再发下载。一个场景经多条路径引用同一版本只计一次，另一个场景再加一次。release 消费租约 ID，重复释放视为错误。ECS 克隆组件不改变计数。动态生成实体引用场景外资源时先申请额外租约，随最后一个使用者销毁而释放。
- **RequestId、切场序号与设备代数** 各自独立。网络回包匹配请求及目标版本，场景提交匹配切场序号，GPU 结果匹配设备代数。旧场景取消不应使其他场景正在等待的同一请求失效。

## 3. 资源定义和导入规则

### Mesh 与 Material

```rust
struct MeshData {
    vertices: Vec<Vertex>, indices: Vec<u32>,
    parts: Vec<SubMesh>, local_bounds: Aabb,
}
struct SubMesh { indices: Range<u32>, material_slot: u16 }
struct Material {
    shader: AssetKey, albedo: AssetKey, tint: [f32; 4],
    alpha: AlphaMode, double_sided: bool, unlit: bool,
}
```

Mesh 首版使用 JSON，顶点为位置 xyz、法线 xyz、UV 两个浮点数，索引为 u32。导入时检查有限数值、索引上界、子区间不越界且长度为 3 的倍数，重算局部包围盒。材质槽只是整数。地图的网格实例提供有序材质列表，scene/build 验证每个槽存在。两个角色可以共享网格但使用不同材质。

Material 文件保存值参数，清单的 deps.shader 和 deps.albedo 指向 Shader 与 Texture。alpha 为 Opaque、Mask(cutoff)、Blend 或 Additive。阈值在 [0,1] 内。tint 和阈值进入实例数据，混合与双面配置选择管线变体。材质本身通常只生成绑定与管线引用。首版不为每个材质复制纹理。

### Texture 与 Shader

```rust
struct ImageData {
    width: u32, height: u32, rgba8: Vec<u8>,
    color: ColorSpace, filter: Filter, address: Address,
}
struct ShaderSource {
    wgsl: String, layout: LayoutId, vs: String, fs: Option<String>,
}
```

Texture 首版读取 PNG，解码为左上为原点、未预乘的 RGBA8。解码前限制尺寸、像素数和预计内存，用受检乘法核对 width × height × 4。颜色图用 Rgba8UnormSrgb，法线与遮罩用 Rgba8Unorm。图集默认 nearest、clamp、单 mip。平铺地面可用 linear、repeat。不同采样方式可共享同一像素纹理，采样器按描述符单独复用。颜色空间不同则区分 GPU 格式。

Shader 保存 UTF-8 WGSL 和入口描述。首版构建时拼接公共代码，运行时只接受完整文件。layout 必须匹配引擎预定义布局，例如 world-v1 对应[渲染器的世界管线](renderer.md)。材质不能随意增加绑定。主场景着色器来自材质或图集，Shadow、Post 和 Overlay 的公共变体由引擎内置。纯深度变体可以省略 fs，镂空投影必须保留裁剪逻辑。源码解码成功后仍需在目标设备创建模块并验证管线。

### Sprite Atlas、动画与粒子

[角色动画资源](animation.md)依赖 SpriteAtlas，保存共享片段和状态机，仅在 CPU 使用。实例进度存入 ECS 的 Animator。

```json
{
  "ppu": 32,
  "frames": {
    "walk_0": {"rect":[0,0,24,44], "pivot":[16,48], "trim":[4,4]},
    "walk_1": {"rect":[26,0,26,44], "pivot":[16,48], "trim":[3,4]}
  },
  "clips": {"walk":{"loop":true,"frames":[["walk_0",100],["walk_1",100]]}}
}
```

图集依赖 page 纹理和 shader，首版单页。rect 单位为像素，pivot 相对原图，trim 是裁剪原点，帧时长单位为毫秒。校验帧矩形在解码后的纹理范围内、名称唯一、PPU 和时长为正、片段非空且帧引用有效。依据实际图片尺寸预计算 UV。帧切换只更新实例数据。图集不再上传第二份像素。ParticleEffect 引用图集和帧名，并保存寿命、发射速率、尺寸曲线和混合模式。

地图、脚本文本和音频字节也走同一依赖与租约流程。地图只供 CPU 构建，脚本交给 QuickJS 编译，音频交给 web/sound 解码。它们自身不产生 GPU 上传任务。

## 4. 依赖图和场景就绪条件

[分块场景](scene.md)将常驻配置和每个块作为独立加载根。块目录、传送门目标和跨块软引用仅用于定位，不进入硬依赖闭包。

[清单样例](examples/assets.json)中的箭头从使用者指向依赖。清单 deps 的键是引用角色，值是逻辑名。实际地图可用 model_0、surface_0 等多组角色，导入器从文件引用生成清单，运行时验证文件没有引用未声明的资源。

```mermaid
flowchart TD
    Town[town_map] --> Mesh[town]
    Town --> Stone[stone]
    Town --> Hero[hero_walk]
    Inn[inn_map] --> Hero
    Stone --> Lit[lit]
    Stone --> Rock[stone_png]
    Hero --> Lit
    Hero --> Page[hero_png]
    Sparks[sparks 可选] --> Atlas[spark_atlas]
    Atlas --> Lit
    Atlas --> SparkPage[spark_png]
```

1. 先校验清单 schema、重复名称、未知种类和角色类型。每个场景分 required 与 optional 两组根。必需根的全部传递依赖均为必需，同一节点同时出现时以必需为准。不能缺失的引用不允许通过可选根绕过。
2. 对根执行三色 DFS。遇到灰色节点输出完整环路径，遇到未知名称输出引用链。必需分支出错阻止加载，可选分支出错只禁用该效果。后序得到依赖在前的发布顺序，同时记录反向边供更新使用。
3. 闭包中独立文件可并发下载和解析。完成单文件解码后先 stage。只有依赖已发布，且跨文件校验通过才 publish。失败向上游传播，不能让父节点永久等待。
4. 以候选场景的版本表解析所有引用，避免构建时混用新旧内容。必需 CPU 依赖齐备才创建候选 World，收集材质与使用阶段组合并预热。脚本准备及 start 成功、必要 GPU 对象和管线可用后，下一固定步才能 commit。
5. 可选资源延后处理。未就绪时跳过粒子、使用占位纹理或静音；就绪后在帧边界替换。失败不得阻塞首帧。若一个可选请求后来成为必要请求，提升同一任务优先级。

示例小镇必需闭包为 7 项，含可选特效共 10 项。旅馆需要 4 项。小镇与旅馆共享 hero_walk、hero_png 和 lit。候选旅馆只需新增 inn_map。两边都要用的资源在切换过程中引用计数为 2，旧场景释放之后降为 1。

## 5. WASM 下的异步加载

```mermaid
sequenceDiagram
    participant S as scene/switch
    participant L as Loader
    participant W as web/fetch
    participant C as Store
    participant G as Renderer
    S->>L: request(scene, sequence)
    L->>C: 分配版本并保留闭包
    L->>W: 分派有限个 FetchRequest
    W-->>L: 邮箱返回请求号和字节或错误
    L->>C: 分批解码、验证、发布
    C-->>G: 经装配点提供只读数据和需求
    G-->>S: 经装配点返回准备结果
    S->>S: 固定步提交或取消
```

| 状态域 | 正常路径 | 异常或回收 |
|---|---|---|
| CPU | Queued → Fetching → Buffered → Decoding → WaitingDeps → Ready | Failed、Cancelled、Evicted，保留版本与来源以便重试 |
| GPU | Absent → Queued → Uploading → PreparingBindings → Ready | Failed、Evicted 或设备变化后回到 Absent |
| 场景 | Planning → Loading → Building → Preparing → Active | Cancelled 或 Failed，继续运行原场景 |

**浏览器端。** 使用 wasm-bindgen-futures 的 spawn_local 驱动 web-sys Fetch。派发时复制 URL、请求号、目标版本和取消信号，先归还 Rust 借用。收到 Response 后检查 ok，再读取 ArrayBuffer，经 Uint8Array 拷入自有字节并投递邮箱。不能依赖 Promise 拒绝处理 404，详见 [Fetch 错误与取消](https://developer.mozilla.org/en-US/docs/Web/API/Fetch_API/Using_Fetch)。首版只用此路径加载大小有界的包内文件，超大内容在构建时分块。跨域资源需服务端允许 CORS。

**每帧预算。** 示例初值为同时下载 4 项、每帧解码 2 ms、上传 4 MiB、创建 1 个新管线变体。先保证当前场景，再处理候选必需和可选项。邮箱按请求号匹配任务，资源版本已变或请求号已替换时丢弃结果。限制已下载待解码字节，达到高水位就暂停派发。单次同步 PNG 解码无法被时间预算中断，2 ms 只限制继续启动任务。大图优先离线切页，再根据实测考虑 Worker。不要跨 await 持有 World、Store 或 RefCell 的可变借用。

**请求合并。** 在途表按同一构建内的完整 URL 和请求参数合并字节下载，每个等待者仍保留自己的 AssetVersion 与解码选项。取消租约只移除该等待者。最后一人离开才 abort，并使请求号失效。网络中断、429 和 5xx 采用有上限的退避重试，尊重 Retry-After。404、格式错误和依赖环直接报告。重试必须生成新请求号。错误包含场景、逻辑名、依赖路径、阶段和原因。

## 6. 缓存层次与 GPU 上传

| 层 | 查找键 | 保留与失效 |
|---|---|---|
| 浏览器 HTTP 缓存 | URL 与响应缓存策略 | 清单短缓存并重新验证，内容变更换 URL，带版本的静态文件可长缓存。首版不额外维护 IndexedDB 副本 |
| 在途字节 | 构建、URL、请求参数 | 仅保留到所有解码消费者取走共享字节，解除 JS ArrayBuffer 引用 |
| CPU Store | AssetVersion | 保留活动场景必需的解码数据。无租约项按最近最少使用顺序回收 |
| GPU 对象 | 设备代数、资源版本、格式与用途 | 同版本跨场景共享。尺寸相关附件另由 gpu/targets 管理 |
| 材质绑定 | 设备代数、布局、纹理视图版本、采样器描述 | 视图替换或布局变化时重建，不把实例色调放进键 |
| 管线 | 设备代数、Shader 版本、入口、布局、附件格式和固定功能状态 | 仅预热实际使用组合。更换颜色格式只影响相关变体 |

### 就绪协议

```rust
struct PrepareReport {
    device_epoch: u64,
    ready: ReadySet,
    pending: Vec<Requirement>,
    failed: Vec<(Requirement, PrepareError)>,
}
enum Requirement {
    Resource(AssetVersion),
    Variant { shader: AssetVersion, variant: VariantId },
}
```

Requirement 是纯数据。VariantId 表示材质和阶段所需的逻辑变体，设备格式等细节由 Renderer 补齐。ReadySet 保存已满足的 Requirement。每帧 prepare 输入活动和候选场景的必要需求以及可选队列，返回当前设备代数的完整结果。切场只检查本候选的必需集合。任一必要项失败则取消候选并保留旧场景，等待项下帧继续。设备变化使旧报告失效。CPU 专用资源不加入 GPU 等待集合。

### 上传任务

| 资源 | 创建与写入 | 何时可用 |
|---|---|---|
| Mesh | 分配 VERTEX 或 INDEX 配合 COPY_DST 的缓冲，分别写入顶点和索引，保持偏移和块长为 4 字节倍数 | 两段都写完且子网格范围有效 |
| Texture | 创建 TEXTURE_BINDING 与 COPY_DST 纹理，按行带调用 Queue::write_texture，记录下一行 | 所有行完成，视图及采样器可用 |
| Shader | 创建 ShaderModule，按布局和入口准备使用中的变体，异步检查验证错误 | 必需变体验证成功，不能只看源码已加载 |
| Material | 等待纹理视图、采样器及布局，创建或复用 BindGroup | 绑定就绪且使用阶段的变体成功 |
| SpriteAtlas | 复用 page 的纹理视图与采样器，帧表留在 CPU | 页纹理与图集绑定就绪，相关管线另查 Variant |
| ParticleEffect | 复用图集与管线，粒子实例由每帧缓冲提供 | 不重复创建静态粒子缓冲 |

RGBA8 图像每行 width × 4 字节。2048² 图片占 16 MiB，独占 4 MiB 帧预算时每帧写 512 行，至少 4 帧才可用。若剩余预算不足一行则延后；若整帧预算也不足一行，按列拆分矩形，最低预算为一个像素。Queue::write_texture 可直接传紧凑行；改用编码器的 buffer-to-texture 拷贝时行距按 256 字节对齐。见 [wgpu TexelCopyBufferLayout](https://docs.rs/wgpu/latest/wgpu/struct.TexelCopyBufferLayout.html)。

Ready 表示资源可供下一次同队列的绘制使用，无需等待 GPU 空闲。最后一块写入排入队列后，必须保证下一次提交包含这些传输；无画面可绘时用空提交推进。上传中的版本不可参与绘制，旧版本保持到替换成功。参考 [wgpu Queue](https://docs.rs/wgpu/latest/wgpu/struct.Queue.html#method.write_buffer)。

调度器每帧合并同一版本任务，先保留当前场景恢复所需带宽，再按依赖顺序处理候选。计算驻留峰值时按完整 GPU 分配大小计费，分帧传输只降低单帧写入量。若活动与候选的必要资源并集超限，先清理无引用缓存和可选任务，再报告容量不足，禁止无限重试。

## 7. 释放、替换和恢复

### 切换小镇到旅馆

1. 旅馆候选先取得自己的闭包租约。小镇继续运行，若旅馆加载失败只释放候选租约。
2. 固定步提交时替换 World，停止旧场景声源、粒子和脚本，移除未完成请求的旧等待者。已经提取的帧持有独立版本引用，直至提交或放弃。
3. runtime.finish 释放旧场景和已提交帧的租约。共享项保持 pins > 0。无人使用的条目进入可淘汰列表，内存压力大时立即清理，否则保留短期复用。
4. 下次 prepare 先移除引用旧视图的绑定和无用变体，再释放无引用的视图、纹理与缓冲。布局、采样器和模块按实际共享关系保留。已编码未提交的对象不能提前 destroy。首版提交后释放应用持有的 wgpu 引用，由后端管理在途使用。
5. CPU 侧释放像素、顶点和临时字节，最后移除无用版本记录。仍在清单内的逻辑资源可保留空槽和来源。内存统计分别记录活跃、可淘汰、待上传与临时字节，避免重复计入共享资源。

### 发布新版本

构建生成新清单后，比较版本 URL、导入参数与依赖集合，沿反向边标记受影响父节点。以 hero_png 为例，即使 hero_walk 的帧文件没变，也要重新校验矩形、重算 UV 和更新纹理绑定。候选版本通过校验、上传和管线准备后，在帧边界整体替换版本表。任何环节失败继续使用旧版本。改变地图结构或脚本 schema 时走完整切场路径。首版可只在重新加载场景时检查更新。

### 设备丢失

递增 device_epoch，废弃旧设备的准备结果、上传游标、绑定和管线。保留 World、租约、CPU 内容与网络任务。新设备先创建默认资源和公共布局，再重建活动场景、候选场景、可选资源。缺少 CPU 数据时按原版本 URL 重取，不能无提示换成新版本。恢复期间暂停提交依赖缺失的画面。

## 8. 实现顺序与验收

| 步骤 | 验证场景 | 通过条件 |
|---|---|---|
| D1 清单与 Store | 菱形依赖、环、缺项、错误类型、旧句柄 | 单闭包去重，失败指向引用链，槽复用后旧句柄无效 |
| D2 异步请求 | 两个场景请求同一图片，取消一个，旧回包晚到 | 下载一次，另一个场景可完成，迟到消息不覆盖新任务 |
| D3 解码 | 损坏 PNG、越界索引、图集帧越界 | 报告具体字段，候选失败不影响活动场景 |
| E1 上传 | 2048² RGBA8，预算 4 MiB，未用其他上传 | 前三帧不可见，第四帧完整排队，材质不得引用半张图 |
| E2 管线 | WGSL 入口错误或布局不匹配 | failed 包含 Shader、变体和错误，候选不会永久 pending |
| E3 生命周期 | 重复切场、取消、恢复设备 | 共享对象不重复创建，无引用缓存可清空，旧设备结果被忽略 |

在仓库根目录运行 `python3 docs/examples/check-assets.py`。脚本只验证示例清单的闭包、共享计数、环、缺失依赖和部分角色类型。浏览器联调时另记录请求合并次数、队列长度、解码耗时、上传字节、变体失败、CPU/GPU 估算占用及切场耗时。
