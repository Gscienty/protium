# 场景管理设计

[架构入口](README.md) · [完整配置](examples/scenes.json) · [配置校验与分块模拟](examples/check-scenes.py) · [资源租约](assets.md) · [ECS](ecs.md) · [渲染提取](renderer.md)

本文定义拟实现的运行时协议。示例从村庄西侧出发，沿街道进入东侧旅馆，再从旅馆返回。一个活动场景拥有一个 World，分块共享这个 World。候选场景构建在独立 World 中，只在固定步边界替换活动场景。

## 1. 数据模型与模块边界

| 类型 | 保存什么 | 是否包含运行时状态 |
|---|---|---|
| SceneDef | Map 名、常驻实体、玩家、主相机、环境、命名出生点、可选脚本入口 | 只保存配置，多个场景可引用同一张地图 |
| MapDef | 空间原点、格长、块边长、TileSet 和坐标到块资源的索引 | 只描述空间，可选用手工定义的地形面和静态网格 |
| TileMap | Map 内的多层格子数据，由块索引和各块的 layers 合成 | 按块生成静态网格、支撑面和障碍索引 |
| TileSet | 格子编码到 UV、材质、通行与碰撞规则的字典 | 多个块共享 |
| ChunkDef | 分层格子、块内局部实体和资源引用 | 可独立加载和释放 |
| PrefabDef | 根组件默认值、有名字的子实例、资源引用 | 只读模板，每次实例化生成独立组件 |
| SceneInstance | 场景实例号、World、Terrain、实体名表、常驻租约、已激活块 | 一次进入创建一个实例 |
| ChunkInstance | 场景实例号、块坐标、请求代数、实体集合、地形记录、生成网格和租约 | 每次重新激活可生成新实体号 |

```mermaid
flowchart TD
    Runtime[app/runtime] --> Switch[scene/switch]
    Runtime --> Stream[scene/stream]
    Switch --> Build[scene/build]
    Stream --> Build
    Switch --> Load[assets/load]
    Stream --> Load
    Build --> Prefab[scene/prefab]
    Build --> Tile[scene/tilemap]
    Build --> World[sim/world]
    Build --> Terrain[sim/terrain]
    Prefab --> Store[assets/store]
    Tile --> Store
```

图中箭头从调用者指向依赖。switch 决定场景生死，stream 计算块需求与取消，build 负责把验证过的计划提交到 World。后两者通过 runtime 借用当前场景，不持有切场控制器。prefab 和 tilemap 只产出数据，不直接生成活实体。

```rust
struct SceneInstance {
    id: SceneId, world: World, terrain: Terrain, spatial: SpatialIndex,
    names: BTreeMap<StablePath, Entity>,
    resident: AssetLease, chunks: BTreeMap<ChunkCoord, ChunkInstance>,
}
struct ChunkInstance {
    epoch: u64, entities: Vec<Entity>, terrain_ids: Vec<SurfaceId>,
    generated: Vec<AssetVersion>, lease: AssetLease,
}
struct SpawnPlan {
    nodes: Vec<NodePlan>, links: Vec<LinkFixup>,
    surfaces: Vec<SurfaceDef>, generated_meshes: Vec<MeshData>,
}
```

## 2. 配置如何解释

[scenes.json](examples/scenes.json) 是完整的场景配置包。顶层 schema 是格式版本，catalog 指向同目录的 [assets.json](examples/assets.json)，只复用其中 assets 字典。entry 指定初始场景与出生点。该包有自己的 scenes 表，不沿用资源示例的 town 和 inn 根。对应关系如下。

| 逻辑名 | 角色与内容 |
|---|---|
| village / street | 常驻 hero 和 follow，四个沿 X 排列的 4×4 块 |
| west、square | 两个 lamp 实例，各有一个 glint 子实体。广场的灯强度覆盖为 4，西侧仍为 2 |
| market、east | 空街道和通往 lodge.entrance 的门 |
| lodge / room / inside | 一块室内地图，外围阻挡，返回门指向 village.outside |
| paving | 0 表示空，1 表示可行走石砖，2 表示有地板但阻挡移动 |

示例中 at 是根对象的位置或子对象相对父级的位置。常驻根用世界坐标，块根从块原点起算，出生点是世界坐标且覆盖玩家根的 at。跟随相机将 at 解释为相对目标的跟随偏移。示例用 Rust 游戏钩子把方向输入映射到玩家 MoveIntent，并在玩家 Enter 携带 Portal 的 Trigger 时请求切场。无需加载会自行生成玩家的 lantern.mjs。配置包含地图布局和所有实体定义，示例资源目录只提供逻辑名与 URL，未附图片、WGSL 或粒子文件。

### TileMap 坐标与生成

地形链接、圆柱扫掠、净空和分块占用规则见[物理与碰撞](physics.md)。

世界 Y 向上，行沿 +Z，列沿 +X。tileSize 以世界单位计，chunkSize 以格计。单字符行是示例的紧凑编码，大型字典可在新 schema 改为整数数组。边界区间左闭右开。

```text
grid  = floor((world.xz - origin.xz) / tileSize)
coord = grid.div_euclid(chunkSize)
local = grid.rem_euclid(chunkSize)
cell  = layers[layer].rows[local.z][local.x]
center.xz = origin.xz + (grid + 0.5) * tileSize
height = origin.y + layer.y
```

例如 x = −0.1、原点为 0、格长为 1、块宽为 4 时，块号为 −1，局部列为 3。角色到达 x = 4 时进入块 (1,0)。索引缺失的区域视为世界边界，已声明但未激活的块暂时不可进入。

1. 校验每层行列、格码、材质、层 ID 和高度。每个非空格生成顶面，按块、层和材质合并为带索引的 MeshData。顶点保留块局部坐标，生成实体的 Transform 只平移一次。示例中的阻挡格只提供地面与障碍，墙体外观可另放模型。
2. 同一批格子生成支撑面和阻挡体。合并相邻同高、同通行规则的矩形。上下重叠的桥面与道路保留独立 SurfaceId，坡道与跨层连接沿用[地形链接规则](integration.md)。相邻块按边界位置和高度配对，在两边都激活后开放通道，卸载前先断开。
3. 每个分块的生成网格以地图版本、块坐标、层、材质和生成器版本为缓存键，注册为 Store 中的派生 Mesh 资源。把 AssetVersion 纳入块租约和 GPU 需求。渲染器沿用普通 MeshInstance 路径。不为每一格分配 ECS 实体。

## 3. Prefab 展开和实体组织

```text
village
├── hero                         常驻，Body + MoveIntent + Sprite
├── follow                       常驻，Camera.target → hero
├── 0,0/lamp                     块属，Light
│   └── 0,0/lamp/glint           ParticleEmitter
├── 1,0/lamp                     块属，Light.intensity = 4
│   └── 1,0/lamp/glint           ParticleEmitter
└── 3,0/enter                    Trigger + Portal
```

稳定路径由场景逻辑名、所有者范围和层级组成，运行时查询再带 SceneId。保留斜杠作分隔符。地图中同名的两盏灯靠块坐标区分。所有权、Transform 父子关系和脚本查询标签分别存储，避免移动相机或重新挂接对象改变资源归属。

**展开规则。** 按配置顺序深度优先展开 children。维护当前模板栈以拒绝 A → B → A，限制递归深度与实体总量。复制组件默认值，应用实例 override，再把 at 转成 Transform。首版只允许覆盖已声明字段，嵌套值整体替换，禁止隐式增加组件。对合并结果做组件 schema 和必需字段检查。模板中的 null 是必须补齐的占位符。glint 使用局部位置 [0,0.2,0]，广场灯的子对象世界位置因此为 [5.5,2.2,2.5]。

**实体引用。** 常驻对象只能强引用常驻对象，块内对象可强引用同块和常驻对象。跨块对象用稳定路径软引用，目标未加载时解析为 None，在激活后重试。禁止跨块 Parent。Portal 引用的是目标场景名和出生点名，预校验时查目录，无须加载目标 World。

### 从 SpawnPlan 到 ECS

| 阶段 | 操作 | 出错时的边界 |
|---|---|---|
| 注册 | 加载脚本并注册组件 schema 和系统，建立候选上下文 | 注册失败不改动活动脚本 |
| 规划 | 展开常驻对象及首批块，生成地形和网格，解析资源版本，校验出生点与净空 | 只丢弃计划并释放其租约 |
| 分配 | 第一遍按稳定顺序分配全部 Entity，建立路径表 | 候选 World 整体丢弃；活动块只回收本批预留槽 |
| 填充 | 第二遍写组件列，解析 Parent、Camera.target 与实体引用，安装地形 | 提交前验证缺失引用和父子环，禁止发布半成品 |
| 初始化 | 设置玩家、Support、相机目标，传播变换，前后位姿相同。运行一次脚本 start，应用启动命令后再补齐新增组件与资源需求 | start 失败取消候选，块重载不重复运行场景 start |
| 发布 | 必需资源与 GPU 变体就绪后，固定步开头发布名称、实体、碰撞和可见列表 | 步内查询只见完整新状态 |

常驻和首批块可先填入隔离的候选 World。对已活动场景的新增块，先在 World 外完成计划和 GPU 准备。步首预留槽、解析链接并构造临时组件记录，校验全部成功后再批量写入。不得在系统遍历时修改列。发布后发送 ChunkEntered，卸载时发送含稳定路径的 ChunkLeft。

## 4. 资源依赖与场景切换

**分开处理硬依赖与索引。** 示例将所有块内联，适合评审和离线验证。生产构建把配置拆为 Scene、Map 索引、TileSet、Prefab 和 Chunk 文件。场景清单只沿硬依赖递归，地图的块目录与传送门目标都是可寻址的索引，不能当成普通 deps。否则会下载全图，也会把双向传送门误判为依赖环。

| 租约 | 需要的资源 | 释放点 |
|---|---|---|
| 场景常驻 | Scene → Map 索引、常驻 Prefab、角色图集、脚本与环境 | 场景退出且最后一帧提交或放弃 |
| 分块 | Chunk → 用到的 TileSet、材质、块内 Prefab、派生网格 | 该块卸载且快照不再引用 |
| 可选表现 | 示例中 glint 的 sparks 及图集 | 取消或退出块时释放，未就绪时跳过发射 |
| 帧 | 当前 RenderFrame 实际引用的版本 | runtime.finish |

构建器从实例和模板字段生成依赖，按组件的角色区分必需与可选。示例的 ParticleEmitter.effect 允许缺省表现，不能让可选资源的缺失导致整个灯无法创建。脚本新增资源也需要显式申请租约。共享项由 Store 去重。

```mermaid
sequenceDiagram
    participant G as 游戏系统
    participant S as scene/switch
    participant L as Loader
    participant B as scene/build
    participant R as Renderer
    G->>S: request(lodge, entrance)
    S->>L: 保留常驻资源和出生区租约
    L-->>S: 必要 CPU 版本齐备
    S->>B: 创建候选 World 和派生网格
    B-->>S: 候选实例与资源需求
    S->>R: 通过 runtime 和 web/start 提交需求
    R-->>S: PrepareReport
    S->>S: 下一固定步检查并提交
    S-->>G: SceneEntered
```

- **发起**：第 N 步玩家进入东门，after_motion 只排队 ChangeScene。按玩家与门去重，加载中不重复响应同门。第 N 步完成后启动新序号；若此时有旧候选，取消旧候选及其等待者。活动场景保留画面，冻结玩家移动。失败时恢复控制，允许离开后再次进入。
- **准备**：先用地图索引定位出生块，加载出生块和 loadRadius 内已声明块。首版以整个首批窗口作为切场屏障。相机范围更大时并入视锥地面覆盖的块。必要配置、脚本、地形、网格、纹理和管线必须全部就绪。maxPending 限制同时处理数，不限制窗口总量。
- **提交**：固定步开始确认最新序号、设备代数、出生点可行走和准备结果。转移背包、任务等白名单游戏数据，重新创建玩家，禁止传递旧 Entity。替换 World、Terrain、脚本与镜头，清空触发历史、旧命令、粒子和输入边沿。出生点避开门区，初始重叠时要求先离开再触发。
- **回收与回滚**：旧场景销毁后由 finish 释放旧帧与租约。任一必需项失败只清理候选，旧 World 和脚本继续有效。晚到结果必须同时匹配 SceneId、切场序号以及对应请求号。设备重建期间等待新报告，禁止按旧报告提交。

## 5. 分块加载、迁移和卸载

```text
Absent → Requested → Building → WaitingGpu → Active → Cooling → Retired
             │            │           │          ↑         │
             └────────────┴───────────┴→ Failed  └─────────┘
```

前三个准备阶段都可取消，取消时递增块请求代数并撤销等待者。块的唯一任务键为 (SceneId, coord, epoch)。重新请求必须用新 epoch，防止旧结果创建重复实体。Failed 可退避重试，必要块失败时边界保持关闭并显示原因。

1. **计算需求。** 使用玩家所在块作中心，取切比雪夫距离不超过 loadRadius 的已声明块，再并入相机地面范围与必要的运动扫掠区域。按出生或行进必需、视野内、距离、坐标顺序派发，最多 maxPending 个未完成任务。大幅传送要先准备目的区域，再移动玩家。
2. **限制开销。** 网络、解码、上传沿用[资源预算](assets.md)。TileMap 按行生成，Prefab 按根分批展开。限制单块实体数和网格大小，超限在构建时拆块。一个块准备未完成前不能进入，碰撞系统沿已激活边界截断移动，避免高速穿越。
3. **激活与迁移。** 步首一次性安装实体、地形和边界链接。玩家和跟随相机始终常驻。移动 NPC 离开原块时，先确认目标块激活并取得所需资源租约，再在步末迁移整个子树的所有权。逻辑出生 ID 保持不变，记录已迁移标记，防止重载原块时复制 NPC。
4. **滞回。** keepRadius 必须不小于 loadRadius。在保留范围或仍被相机、运动、任务占用时维持 Active。连续离开保留范围 graceTicks 步后才卸载，期间回到范围则取消倒计时。处于 Cooling 的实体仍接受模拟和渲染。
5. **卸载。** 步首确认无占用，保存已拾取物品、开门等持久差异，断开边界链接，注销触发和碰撞索引，清理声源与粒子并按子先父后销毁块属实体，移除路径映射。旧帧完成后释放派生网格和块租约。重新进入先展开模板再应用差异，永久删除项不再生成。存档键由场景逻辑名、地图版本和稳定出生路径组成。

**示例时序。** 仅计算玩家窗口时，初始中心 0 加载 west、square。中心到 1 加载 market，到 2 加载 east。中心到 3 时 west 超出保留半径 2，连续 30 步后回收，square 仍保留。若玩家先进入传送门，直接走整场退出流程，无需等待冷却。返回 village.outside 时出生在 x=13.5、z=2.5，避开门中心 x=14.5、z=1.5。

## 6. 实施与验证

运行 `python3 docs/examples/check-scenes.py`。该脚本校验示例中的格子尺寸与编码、资源种类、模板展开、覆盖隔离、出生点、门目标和相机引用，模拟负坐标换算和沿街移动后的保留窗口。展开全部块后村庄有 7 个配置实体、旅馆有 3 个，不计派生地面网格。脚本不包含真实 ECS、网络、碰撞求解和 GPU 上传。

| 里程碑 | 前置 | 必须通过的集成测试 |
|---|---|---|
| D1 模板与地图 | 资源解码、World | 递归模板、重复路径、父子环与无效引用均在发布前失败 |
| D2 首次进入 | D1、地形、相机 | 出生区域完整、脚底有支撑，镜头首帧无跨场景插值 |
| E1 双向切换 | D2、PrepareReport | 连续请求两次，乱序回包只提交最新候选；损坏地图保持旧场景 |
| E2 动态分块 | E1、分块生成网格 | 慢网时角色不坠落，取消再请求不会重复生成，重返后拾取状态仍在 |
| E3 回收 | E2、资源统计 | 多次往返后活动实体数和租约数回到基线，共享纹理不会重复上传 |
