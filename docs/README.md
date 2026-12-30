# Protium · WASM + wgpu 的 HD-2D 引擎架构

本文是设计提案。仓库当前使用 Rust 2024，默认编译目标为 `wasm32-unknown-unknown`。下文的模块、接口和参数均为建议，尚未实现。

首个可玩场景是一座小镇。像素角色能从石桥下穿过，再沿坡道走上桥面。桥栏能遮住角色的腿，树叶的透明空隙能透出角色，镜头跟随时对话框保持清晰。这个场景同时检验空间模型、遮挡、动画和 UI 的协作。

**核心设计是让模拟和画面共享世界坐标，通过每帧只读快照交接。** 模拟决定角色站在哪里，表现系统决定画哪一帧、朝向哪里，渲染器决定哪些像素可见。游戏代码无需操作浏览器对象或 GPU 资源。

## 1. 从功能模块开始

| 要解决的问题 | 查阅位置 |
|---|---|
| 普攻、技能、命中、伤害和 Buff 如何结算？ | [战斗设计](combat.md) · [配置](examples/combat.json) · [脚本](examples/combat.mjs) |
| 八方向角色如何走路、挥剑和施法？ | [动画系统设计](animation.md) · [角色配置](examples/hero-animation.json) · [游戏脚本](examples/hero-animation.mjs) |
| 角色怎样滑墙、爬坡、穿桥和触发事件？ | [物理与碰撞](physics.md) · [石桥算例](examples/bridge.json) |
| 场景如何创建实体、切换地图和按块加载？ | [场景管理设计](scene.md) · [完整场景配置](examples/scenes.json) |
| 资源如何定义、加载、上传、共享与释放？ | [资源管理设计](assets.md) · [示例清单](examples/assets.json) |
| Mesh、Sprite、Particle 和 Shadow 如何进入 wgpu 管线？ | [渲染器详细设计](renderer.md) |
| 如何创建实体、操作组件、注册和调度系统？ | [ECS 编程接口](ecs.md) · [完整游戏示例](examples/lantern.mjs) |
| 脚本如何控制 ECS，Mesh、Sprite、Shadow、Particle 等如何绘制？ | [脚本与渲染对象设计](script-render.md) |
| 要创建哪些 Rust 文件，每个文件可以依赖谁、维护什么状态？ | [63 个功能模块与直接依赖表](modules.md) |
| 谁持有 World、GPU 和资源，如何在一帧中借用它们？ | [装配点、接口和读写顺序](integration.md) |
| 怎么从空仓库推进到能走动的小镇？ | [开发任务 A 至 G 和脚本分支 S 与验收用例](integration.md#5-按可运行结果拆开发任务) |

### 核心依赖关系

虚线表示游戏控制命令，实线箭头从使用方指向它依赖的模块。图中按功能合并了部分文件，例如场景管理通过 `scene/build` 创建世界。具体文件之间的直接依赖见[模块表](modules.md)。

```mermaid
flowchart TD
    Script[游戏脚本] -.->|返回命令| Host[QuickJS 宿主]
    Host -.-> Adapter[ScriptGame]
    Adapter -.->|校验后的游戏命令| Runtime[运行时]
    Start[Web 入口] --> Host
    Start --> Adapter
    Adapter --> Interface[ScriptHost 接口]
    Host --> Interface
    Start --> Runtime
    Runtime --> ECS[ECS 系统调度]
    ECS --> World
    Start --> Renderer[渲染器]

    Runtime --> Scene[场景管理]
    Runtime --> Motion[移动与碰撞]
    Runtime --> Extract[渲染提取]

    Scene --> Assets[资源管理]
    Scene --> World[世界与组件]
    Motion --> World
    Motion --> Terrain[地形索引]

    Extract --> World
    Extract --> Camera[相机]
    Extract --> Animation[动画]
    Extract --> Frame[渲染快照]

    Renderer --> Frame
    Frame --> Geometry[Mesh / Sprite / TileChunk]
    Frame --> Lighting[Light / Shadow / Environment]
    Frame --> Effects[Particle / Trail / Decal]
    Frame --> Views[Camera / PostProcess]
    Renderer --> Cache[GPU 资源缓存]
    Renderer --> Passes[渲染阶段]

    Cache --> Assets
    Cache --> Context[GPU 上下文]
    Passes --> Pipeline[渲染管线]
    Pipeline --> Context
```

- **世界与渲染器通过快照交接。** 世界模块不依赖渲染器。渲染提取模块结合相机和动画生成 `RenderFrame`，渲染器读取快照，无需查询 `World`。
- **CPU 与 GPU 资源分开管理。** 资源管理模块保存解码数据和版本，GPU 缓存负责上传并持有纹理和缓冲区。设备重建时可按版本重新上传，保留当前游戏状态。

### 源码依赖示例

先使用单个 crate，父模块负责组织文件。下图只展示关键源码依赖，箭头从调用方指向依赖方。完整边集见模块表。运行时返回值可以沿箭头反向传递。

```mermaid
flowchart TD
    Start[web/start] --> Runtime[app/runtime]
    Start --> Renderer[gpu/renderer]
    Start --> Web[web/dom, fetch, sound]
    Runtime --> Switch[scene/switch]
    Switch --> Build[scene/build]
    Runtime --> Stream[scene/stream]
    Stream --> Build
    Build --> Prefab[scene/prefab]
    Build --> Tiles[scene/tilemap]
    Switch --> Load[assets/load]
    Load --> Store[assets/store]
    Build --> Store
    Build --> World[sim/world]
    Runtime --> Combat[combat/resolve]
    Combat --> Animator[sim/animator]
    Runtime --> Animator
    Animator --> Markers[sim/anim_events]
    Runtime --> Move[sim/move_body]
    Move --> World
    Move --> Terrain[sim/terrain]
    Move --> Support[sim/support]
    Move --> Collision[sim/collision]
    Collision --> Spatial[sim/spatial]
    Build --> Terrain
    Runtime --> Extract[render/extract]
    Extract --> World
    Extract --> Frame[render/frame]
    Renderer --> Frame
    Renderer --> Cache[gpu/cache]
    Cache --> Store
    Renderer --> Passes[passes]
```

游戏项目可用 QuickJS 脚本经 ScriptGame 适配，也可直接实现 `game/hooks` 的 Game 接口，拥有任务、战斗、对话和存档规则。游戏入口调用通用启动函数并传入具体游戏实例。引擎只依赖接口。

## 2. 一帧怎样运行

建议模拟步长为 1/60 秒。浏览器一次帧回调可以执行零到多个模拟步，最后绘制一次。

1. **收集。** 平台回调只入队。帧开始时合并尺寸变化，接收资源结果，按预算上传必要资源，更新输入状态。UI 消费确认、返回等动作后，剩余动作交给游戏。
2. **固定步更新。** 保存上一位姿 → 应用待处理命令 → 游戏计算意图 → 动作锁定 → 碰撞求解 → 传播变换并检测触发区 → 采样动画并投递标记 → 游戏处理接触、命中与交互 → 提交实体增删 → 更新世界变换和特效。每步把音效等一次性事件转存到帧队列。
3. **生成表现。** 用累积剩余时间除以步长得到插值系数，在前后两次位姿间插值。相机跟随同一插值位置。瞬移和出生时将前后位姿设为相同值。基于镜头计算方向帧和可见集合。
4. **提取并提交。** 生成世界快照和 UI 列表，消费音频队列。渲染器写入实例缓冲，编码各阶段，提交并呈现。即便本帧无法绘图，也要独立消费音频事件。

按住移动键的状态在每步可读，按下和释放边沿按顺序保留到下一个模拟步，仅消费一次。这样高刷新率下不会漏掉短按，低刷新率下也不会重复确认。单帧建议最多追赶 5 步，超额丢弃整步积压并计数。页面隐藏时暂停本地模拟并清空按键，恢复时重置时间基准。

### 模块交接契约

以下为简化的 Rust 接口草图，省略具体组件定义。

```rust
struct RenderFrame {
    camera: CameraView, environment: EnvironmentData, post: PostSettings,
    meshes: Vec<MeshInstanceData>, sprites: Vec<SpriteInstance>,
    particles: Vec<ParticleInstance>, blobs: Vec<BlobInstance>,
    lights: Vec<LightData>, main: Vec<ItemRef>,
    shadow_views: Vec<ShadowView>, ui: Vec<UiQuad>,
}

trait Game {
    fn before_motion(&mut self, game: &mut GameAccess, input: &Actions, dt: f32);
    fn after_motion(&mut self, game: &mut GameAccess, events: &StepEvents);
}

trait RenderBackend {
    fn prepare(&mut self, assets: &Store, required: &Requirements, budget: usize) -> PrepareReport;
    fn draw(&mut self, frame: &RenderFrame, assets: &Store) -> DrawResult;
}
```

快照只含值和句柄，禁止持有世界组件引用。每次提取复用向量容量。资源版本在帧开始时统一发布，绘制期间保持稳定。测试时可以用记录快照的实现替换真实渲染器。

## 3. HD-2D 空间约定

- **世界。** 右手坐标系，Y 向上，XZ 为地面，默认一格一个世界单位。美术清单记录每单位像素数，例如 32 px/unit 下，32×48 像素的角色占 1×1.5 个世界单位。裁掉透明边后保留原始脚底锚点偏移。
- **移动。** 角色根节点位于脚底，碰撞体独立于精灵。相机的前向和右向投影到地面并归一化，用于把屏幕方向转换成移动意图。桥面和桥下可共享 XZ，移动系统依据当前支撑面、坡道连通性、步高和头顶净空选择落脚高度。直接选择最高表面会让角色跳上桥。
- **相机与动画。** 首版使用固定俯角的正交相机。角色四边形绕 Y 轴朝向镜头，保持脚底不动。用角色朝向相对镜头的水平夹角选择四向或八向帧，在扇区边界加入迟滞，防止反复切帧。攻击命中由模拟步判定，避免掉帧改变战斗结果。
- **像素稳定。** 精灵使用最近邻采样，图集边缘做颜色扩展并留间距。可选低分辨率世界画布配合整数倍放大。需要像素对齐时统一量化相机在画面平面上的平移，保留模拟精度。斜向几何和任意缩放下无法保证所有像素严格对齐。
- **拾取。** 指针先从 CSS 坐标转换到画布像素，再扣除视口留边，最后通过逆视图投影矩阵构造射线。与世界碰撞体求交后，按距离和可交互性筛选目标。

## 4. 渲染管线

详见[渲染器设计](renderer.md)，包括组件、快照、批处理、GPU 布局、附件和编码顺序。

首版选用前向渲染。场景网格和像素角色共用视图投影、主颜色目标和深度缓冲。下表按执行顺序排列。

| 阶段 | 读取 | 输出与规则 |
| --- | --- | --- |
| 准备 | 快照、资源版本 | 按管线、材质、图集组织不透明批次，上传实例数据。半透明实例按相机空间深度从远到近排序 |
| 阴影（可选） | 主光源、遮挡物 | 输出方向光阴影图。角色初期用脚底接触阴影，避免纸片侧面投影过薄 |
| 不透明场景 | 地形、建筑、灯光、阴影图 | 清空颜色与深度，绘制并写深度 |
| 镂空精灵 | 角色、树叶、栅栏 | 透明度低于阈值的片元丢弃，其余进行深度测试并写深度，让背景能从空隙透出 |
| 半透明 | 当前颜色、只读深度、烟雾、水面 | 深度测试开启、深度写入关闭，使用预乘透明度混合。仅合并排序后相邻的兼容批次 |
| 后处理 | 场景颜色、深度 | 可选景深、泛光和调色，输出至显示目标。中间纹理交替读写 |
| 界面与呈现 | 世界画面、UI 列表 | 按显示分辨率绘制文字和控件，最后呈现 |

光照在线性空间计算。精灵共享场景环境光和方向光，可用美术指定的法线，让亮度在角色转向时保持稳定。景深以主角所在的视空间深度为焦点，设置覆盖整个角色的清晰范围。先验证无后处理画面，再逐项开启效果。

**石桥场景的协作过程。** 角色走到桥下时，移动系统仍选择下层道路。提取阶段按脚底高度生成角色四边形。桥面先写入深度，角色只在未被遮挡的位置通过测试。走上坡道后脚底高度连续增加，角色自然出现在桥面上方。桥栏按真实位置参加深度测试。若桥底发生穿插，先检查碰撞净空、脚底锚点和四边形高度，再检查深度图。全局按屏幕 Y 排序无法表达上下两层关系。

## 5. 启动、加载与恢复

1. Web 入口初始化 WASM，传入 Canvas 和首场景标识。并行启动图形设备初始化与资源清单读取。设备不可用时显示失败原因和重试入口，首版不承诺 WebGL 回退。
2. `scene` 请求地图及依赖。地图描述实体原型、局部变换、网格或图集引用、碰撞面、灯光和出生点。资源以稳定路径或 ID 引用，运行时解析成带代数的句柄，避免旧句柄命中复用槽位。
3. CPU 资源经历排队、读取、解码、就绪或失败。GPU 缓存独立追踪上传状态，以句柄和内容版本查找。按帧限制上传字节数，大纹理分块处理，避免首帧集中上传。
4. 地图、碰撞和必要视觉资源就绪后，在模拟步边界切换场景。可选资源使用占位图或静音。必要资源失败则保留旧场景并允许重试。每次切场携带请求编号，过期结果不得创建实体。
5. 卸载时移除场景实体和声源，释放资源引用。快照使用结束后回收无人引用的缓存。保留必要 CPU 数据或重新读取地址，以便设备重建后恢复。

画布尺寸为零时跳过绘制，恢复后按实际像素尺寸重配 Surface 和相关附件。临时取帧超时跳过本帧，Surface 失效时重新配置，设备丢失时暂停提交、重建设备和缓存，保留世界状态。音频在首次有效用户交互时尝试启用，启用前丢弃过期的一次性声音。

## 6. 实施与验证

按[开发任务 A 至 G 和脚本分支 S](integration.md#5-按可运行结果拆开发任务)推进。模块表修改后运行 `python3 docs/check_modules.py`，检查依赖是否仍能按表中顺序构建。
