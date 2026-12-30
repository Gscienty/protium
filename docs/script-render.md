# 游戏脚本、ECS 与渲染对象

[架构总览](README.md) · [源码依赖](modules.md) · [帧调度](integration.md)

## 1. Script 决定行为，Runtime 安排执行，ECS 保存结果

游戏作者在脚本里编排任务、NPC、交互和演出。运行时控制固定步和调用时机。ECS 由现有 Entity、组件列、World 和按阶段执行的 Rust 系统组成，不再建立一份 JS 世界。脚本是高层控制入口，也可以作为一个 ECS 系统批量处理挂了 ScriptBinding 的实体。实体销毁时解除绑定。

```mermaid
sequenceDiagram
    participant S as 游戏脚本
    participant R as Runtime / ScriptGame
    participant W as ECS World
    participant G as Renderer
    R->>W: 查询绑定实体和订阅字段
    R->>S: tick(动作、只读投影、上步事件)
    S-->>R: 命令数组
    R->>W: 校验后写入移动意图
    R->>W: 移动、触发、动画与结构变更
    W-->>R: 暂存接触事件，生成表现快照
    R-->>G: 经 web/start 提交 RenderFrame
```

### Web 上如何接入 QuickJS

首选验证 **浏览器 JS 宿主 + 独立 QuickJS WASM 模块**。Rust 仍编译到 wasm32-unknown-unknown。通过 JS 胶水加载 quickjs-emscripten，在启动时等待模块初始化，随后用同步桥执行固定步。这个方案需要额外的 WASM 下载、内存和跨堆复制，先测量再定为默认后端。项目可继续使用原生 Rust Game。

- **装配**：web/start 创建 QuickJsHost，再构造 ScriptGame&lt;QuickJsHost&gt; 作为 Runtime 的 G。ScriptGame 实现 game/hooks 的 Game，依赖抽象 ScriptHost。web/quickjs 实现该接口，只有此处接触 JS 绑定。脚本不能在回调中重入 Runtime。
- **加载**：地图声明脚本逻辑名，清单把预打包的 JS 文本列为依赖。候选场景用独立上下文编译并验证 register 导出并编译系统顺序，失败则取消候选。切换时先替换绑定和上下文，再释放旧句柄。启动时运行 start，首步传入 Spawned 事件，切场时清掉旧事件。脚本内局部变量仅作临时状态，需存档的任务进度通过命令写回游戏状态。
- **通信**：每个固定步调用一次 before_motion，首版用一对 JSON 字符串交换输入和命令。只投影订阅字段，实体引用为场景、槽号和代数组成的字符串。after_motion 收集接触供下一步读取。脚本路径的碰撞响应因此延迟一个固定步，阻挡和滑动仍由 Rust 当步完成。
- **失败处理**：限制运行时内存、栈、执行时间、回传字节和命令条数。超时用中断回调终止。先整批验证类型、有限数值、资源白名单、实体代数与写入权限，再提交。异常时丢弃本批，清零脚本移动意图，记录场景与步号并停用故障上下文。首版只加载项目自带脚本，不开放 DOM、网络或原生指针。

### 游戏入口和调度

游戏模块导出 register(ecs)，宿主 SDK 内部的 tick 负责调用已注册的系统。详见 [ECS 存储、组件 API 与调度规则](ecs.md) 和 [收集萤火虫点亮路灯的完整脚本](examples/lantern.mjs)。桥区触发也可以用相同接口实现，在系统中读取上步 Enter 事件并 patch 灯光强度。

## 2. 渲染对象目录

[渲染器详细设计](renderer.md)给出了核心对象的组件字段、提取算法和 GPU 布局。

实体使用 Transform 与可选组件组合。Mesh 和材质是共享资源，MeshInstance 是一次放置。ParticleEmitter 是实体，存活粒子默认属于粒子池。Shadow 分为投射配置、接收配置、独立的脚底阴影和生成阴影图的阶段。不同对象可以共用绘制阶段。

| 组件或场景对象 | 必需数据与依赖 | 提取产物与消费位置 | 计划 |
|---|---|---|---|
| Camera | 投影、视口、可见层、跟随目标 | CameraView → 剔除、各阶段相机常量 | B/E |
| MeshInstance | 网格、材质、局部包围盒 | MeshInstance → opaque 或 blend | B |
| Sprite / Billboard | 图集、帧、脚底锚点、朝向模式 | SpriteInstance → 镂空或混合批次 | B |
| TileChunk | 格子、坡面、瓦片材质 | 建图时烘焙为分块网格，碰撞另交 terrain | D/E |
| InstancedMesh | 共享网格、实例位姿与色差 | 按分块剔除后批绘草木、路灯 | G |
| DirectionalLight | 方向、色温或颜色、强度 | 主光常量 → opaque、blend、shadow | E/G |
| PointLight / SpotLight | 位置、范围、锥角 | 可见灯列表 → 前向光照，首版限制数量 | G |
| ShadowCaster / Receiver | 投射开关、接收标志、镂空阈值 | 光源视锥投射列表 → shadow，接收材质采样阴影图 | G |
| BlobShadow | 脚底、支撑面、半径、透明度 | 贴地四边形 → blend，按离地高度淡出 | E |
| ParticleEmitter | 发射速率、种子、寿命、速度、材质 | fx 粒子池 → 面向相机实例 → blend | G |
| Trail / Ribbon | 采样点、宽度曲线、寿命 | 连续条带网格 → blend，适合剑光和尾迹 | 扩展 |
| Decal | 投影范围、材质、接收层 | 首版贴地网格 → blend，适合足迹和标记 | 扩展 |
| WaterSurface | 水面网格、流速、法线纹理 | 透明批次，折射另需不透明颜色副本 | 扩展 |
| WorldLabel | 字形图集、文字、锚点 | 世界空间字形 → 深度测试，屏幕 HUD 另走 overlay | F |
| Sky / Environment | 环境色、雾参数、天空纹理 | 背景与场景着色常量，首版只用环境色 | E/G |
| ReflectionProbe | 区域、预烘焙立方体贴图 | 按区域选择材质反射输入 | 扩展 |
| FogVolume | 包围体、密度、颜色 | 局部雾参数 → 基于深度的合成 | 扩展 |
| PostProcessVolume | 区域、权重、优先级、焦点 | 合成相机效果参数 → post | G |
| Occluder | 简化遮挡体、可见层 | 生成保守可见集合，不直接绘制 | 扩展 |
| SkinnedMesh | 骨架、权重、骨骼矩阵 | 蒙皮实例 → 主场景和阴影使用同一姿态 | 扩展 |

### 渲染器内部依赖

```mermaid
flowchart TD
    Renderer[Renderer] --> Frame[RenderFrame]
    Renderer --> Batch[批次构建]
    Renderer --> Shadow[Shadow 阶段]
    Renderer --> Opaque[不透明与镂空]
    Renderer --> Blend[透明阶段]
    Renderer --> Post[后处理]
    Batch --> Frame
    Frame --> Geometry[Mesh / Sprite / TileChunk 实例]
    Frame --> Effects[Particle / BlobShadow / WorldLabel]
    Frame --> Lighting[Light / Environment / ShadowView]
    Frame --> View[Camera / PostProcess 参数]
    Shadow --> Casters[按光源筛选的投射批次]
    Opaque --> Solid[实体网格与镂空精灵批次]
    Blend --> Transparent[透明网格与粒子批次]
```

Frame 下的节点代表快照数据，不能反向引用 ECS。渲染提取先按层和包围盒选出相机可见对象，再独立筛选主光投射体。镜头外的树也可能在镜头内投影。两份列表共享实例索引，不能先删掉全部镜头外实例。薄片角色默认用 BlobShadow，开启真实投影时复用主绘制的图集帧与透明阈值。

## 3. 验证门槛与参考

- **脚本验证**：先用假宿主测试输入投影和失效实体，再在浏览器验证加载、异常、死循环中断、重复切场释放。分别测量 0、100、1000 个绑定的序列化、执行和回传耗时，以及两份 WASM 的内存。未通过前保留 Rust Game 路径。
- **渲染验证**：固定相机比较遮挡、角色脚底和离屏投影。重复触发桥灯时核对一步一次的事件数、粒子池上限与透明绘制顺序。
- 对象分类参考 Godot 的 [VisualInstance3D](https://docs.godotengine.org/en/stable/classes/class_visualinstance3d.html) 和 [GeometryInstance3D](https://docs.godotengine.org/en/stable/classes/class_geometryinstance3d.html)。世界与表现分离参考 Bevy 的 [ECS](https://docs.rs/bevy/latest/bevy/ecs/index.html) 和 [组件提取](https://docs.rs/bevy/latest/bevy/render/extract_component/index.html)。
- 嵌入方案参考 [QuickJS 手册](https://bellard.org/quickjs/quickjs.html) 和 [quickjs-emscripten 项目](https://github.com/justjake/quickjs-emscripten)。上述调度、命令协议和里程碑是 Protium 的设计选择。
