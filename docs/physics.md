# HD-2D 角色物理与碰撞

[总览](README.md) · [模块依赖](modules.md) · [ECS 与脚本](ecs.md) · [场景管理](scene.md) · [石桥配置](examples/bridge.json) · [规则校验](examples/check-physics.py)

首版实现贴地的运动学角色控制器。XZ 平面决定行进方向，Y 由连续的支撑面决定。碰撞使用世界单位和物理形状，精灵透明轮廓、Billboard 朝向、阴影和绘制顺序均不参与求解。首版支持静态障碍、角色间阻挡、坡道、台阶、桥洞和多层触发区。悬崖默认阻挡，跳跃、自由落体、移动平台、箱子堆叠和刚体冲量留给后续独立求解器。

## 1. 哪些数据归谁

```mermaid
flowchart LR
    Game[QuickJS / Rust 游戏系统] -->|MoveIntent| M[sim/move_body]
    W[ECS World] -->|Body + Collider + Support| M
    Scene[scene/build] -->|静态地形| T[sim/terrain]
    Scene -->|障碍和传感器| I[sim/spatial]
    T --> S[sim/support]
    S --> M
    I -->|候选| N[sim/collision]
    N -->|最早接触| M
    M -->|位姿和支撑面| W
    M -->|实际移动轨迹| Z[sim/triggers]
    Z -->|Enter / Exit| Game
```

图中表示数据传递。World 保存组件，场景持有 Terrain 和 SpatialIndex，索引只存代理与完整标识。app/runtime 在固定步内按顺序调用系统，渲染提取只读取求解后的前后位姿。下列 Rust 片段描述接口，省略派生和容器实现。

### Body、Collider、Trigger

```rust
enum BodyKind { Static, Character }
struct Body {
    kind: BodyKind, max_speed: f32,
    step_up: f32, snap_down: f32, max_slope_deg: f32, skin: f32,
    actual_velocity: Vec3,
}
struct MoveIntent { velocity_xz: Vec2 }
enum Shape {
    Cylinder { radius: f32, height: f32 },
    Box { half_extents: Vec3 },
}
struct Filter { layer: u32, mask: u32 }
struct Collider { shape: Shape, offset: Vec3, filter: Filter, enabled: bool }
struct Trigger {
    shape: Shape, offset: Vec3, filter: Filter, enabled: bool,
    required_surface: Option<SurfaceId>, continuous: bool,
}
struct Support {
    surface: SurfaceId, point: Vec3, normal: Vec3,
}
```

| 类型 | 规则 |
|---|---|
| Body | 控制移动策略和限制。Character 是无父节点的根，求解器独占位置写入。无 Body 的障碍按 Static 建立代理 |
| Collider | 实体阻挡体。首版角色为竖直圆柱，静态障碍可用轴对齐盒或圆柱。offset 指向形状中心，角色默认值为 (0,height/2,0) |
| Trigger | 非阻挡传感器，独立于 Collider。门可同时有门板和比门板大的感应区。偏移默认为零，halfExtents 表示盒的半尺寸 |
| MoveIntent | 每步清零，接收世界空间 XZ 目标速度。actual_velocity 根据实际位移除以 dt 计算，包括坡面高度变化 |
| Support | 脚底接触点、面标识和向上单位法线。提供给脚步声、导航、BlobShadow 和动画。地形块被重新加载后必须重新解析标识 |

首版每个实体各允许一个 Collider 和 Trigger，复合静态形状用独立子实体。形状使用世界尺寸，物理根保持单位缩放，盒不跟随精灵旋转。拒绝非有限数、非正尺寸、负皮肤间距、重复几何定义和不支持的旋转盒。

为兼容 [lantern.mjs](examples/lantern.mjs) 与 [scenes.json](examples/scenes.json)，导入时把 Body 的 radius、height 简写拆为 Character 和独立 Collider。显式 Collider 与简写同时出现时报错。Trigger.halfExtents 简写展开为盒传感器。以下两种角色写法等价。

```json
{
  "compact": {"Body":{"radius":0.25,"height":1.5}},
  "explicit": {
    "Body":{"kind":"Character","maxSpeed":4,"stepUp":0.25,"snapDown":0.3,"maxSlopeDeg":30,"skin":0.01},
    "Collider":{"shape":"Cylinder","radius":0.25,"height":1.5,"offset":[0,0.75,0],"layer":"Actor","mask":["World","Actor","Zone"]}
  }
}
```

过滤层建议为 World=1、Actor=2、Zone=4。双方均满足 (A.mask & B.layer) != 0 才参与，反向同样检查。默认 World 和 Zone 只查询 Actor，Actor 查询三层。同一根实体的代理互相忽略。物理层用于交互类别，楼层使用支撑面和实际高度判断。

## 2. 地形、坡道与桥洞

### 支撑面格式

SurfaceId 包含场景实例号、块坐标、块代数和局部面号。配置以稳定名称引用面，激活时转换。一个 XZ 网格桶可以含多张面，禁止将高度压成单值。矩形面由 rect=[x0,z0,width,depth]、基准高度 y、两轴总升高 riseX 和 riseZ 描述，未填升高视为 0。

```text
a = riseX / width               b = riseZ / depth
h(x,z) = y + a*(x-x0) + b*(z-z0)
normal = normalize(-a, 1, -b)
可行走条件 = sqrt(a²+b²) <= tan(maxSlopeDeg * π/180)
```

首版按水平投影速度移动，固定 XZ 速度上坡会增加沿坡实际速度。脚底以中心点采样支撑面，脚边允许少量悬空。无链接的边界和悬崖按圆柱半径缩进，已开放接缝不缩进。接缝端点仍需预留半径，窄于直径加两倍 skin 的入口不能通过。

### 在多张面之间选路

1. 出生或传送先按指定面名定位。未给面名时只接受与目标脚底 Y 在容差内且具有净空的面。仍有歧义时要求配置明确指定面。禁止出生时直接吸附到最高处。
2. 正常移动始终优先保持当前 Support。沿本步线段找首次离开当前面的位置，在该点比较两侧高度。只有共边、有正长度重合区间、双向声明链接且目标块已激活，才产生候选。TileMap 可在构建时为同层连续格自动生成链接。
3. 目标面的坡度合格，且 −snapDown ≤ 目标高度 − 当前高度 ≤ stepUp。检查抬脚前后完整角色空间，台阶上方有低梁也要拒绝。多个合法去向按显式入口优先级、绝对高差、稳定面名依次选择。边界上用移动方向判定下一侧，避免零距离来回切换。
4. 候选成功后以新面继续处理剩余位移。失败时把封闭边段作为墙参与扫掠，在角色外缘接触处停下或沿边滑动。单步穿过多个格子时逐条处理，不能只比较起终点。
5. 桥面有独立厚度，配置 thickness > 0 时在其占地内建立实体板，范围为 [h−thickness,h]。从桥下接近时检测整个圆柱足迹与板的重叠，头顶加 skin 不得超过板底。桥上站立时脚底接触自身支撑板的顶面不构成穿透。桥墩和栏杆另建有高度范围的静态 Collider。首版实体板仅支持水平面，斜坡是可行走面，坡底如需阻挡另配碰撞体。

### 石桥算例

[完整物理配置](examples/bridge.json) 可作为 Map 的手工地形输入。paths 只用于测试。俯视示意中 Z 向下，桥面覆盖道路的一部分。

```text
                X=0    2   3       5           8
Z=0               ┌────────┬───────┬───────────┐
                  │ road   │bridge │           │
Z=2               │  A ────┼── B ──┼── C       │
Z=4               ├─────┬──┴───────┴───────────┘
                  │side │  │ ramp  │ 高端 y=2
Z=6               │  ↓  │  │   ↑   │ 中点 y=1
                  │     │  │       │
Z=8               ├─────┴──┴───────┤ 低端 y=0
Z=9               │  └─────────┘   │ approach
Z=10              └────────────────┘
```

| 走法 | 途经的 XZ 坐标 | B 点 (4,2) 的结果 |
|---|---|---|
| 从桥下横穿 | (1,2) → (6,2) | road，脚底 0，头顶 1.5，桥底 1.8，不触发钟 |
| 绕到桥上 | (1,2) → (1,9) → (4,9) → (4,2) | road → side → approach → ramp → bridge，脚底 2，触发钟 |
| 原路下坡 | 沿上一行反向 | 坡面连续降到 0，再返回道路 |

坡道升高 2 格、水平长度 4 格，坡角约 26.57°。最大坡度 30° 的角色可通行，20° 的角色停在坡脚。桥下净空检查对 1.5 格高的角色成立，对高度 1.8 且 skin=0.01 的角色失败。角色在桥面经过桥墩时，高度区间不相交，不能被桥墩挡住。

## 3. 碰撞检测与移动求解

### 广阶段与精确检测

sim/spatial 用 XZ 均匀网格，初始桶宽 2 格。静态障碍随块安装，角色和传感器在变换变化时更新。代理跨多个桶时用 (SceneId,Entity,代理类型) 或地形记录 ID 去重。查询取起终点包围盒的并集，按半径与 skin 扩张，坡面高度区间同时包含两端脚底与头顶。先过滤类别、所有者和 Y 范围，再运行精确检测。

| 对象对 | 检测方法 |
|---|---|
| 圆柱与圆柱 | XZ 圆心距平方对比半径和平方。扫掠时解相对位置与位移的二次方程，取有效时间区间 |
| 圆柱与轴对齐盒 | 静态时把圆心夹到盒的 XZ 矩形求最近点。扫掠时测四条向外偏移半径的边及四个圆角，保留各自有效区域内的根 |
| 盒与盒 | 三轴区间重叠，用于静态传感器检查。首版不提供移动盒角色 |
| 圆柱与封闭边 | 线段扩为胶囊形区域，测边和两个端点。墙角按最早接触时间处理 |

沿每一段平面运动，脚底 y(t) 为线性函数。分别求水平重叠时间区间与竖直重叠时间区间，取它们和 [0,1] 的交集。只测水平首次接触时的高度会漏掉斜坡上逐渐压低的天花板。若由净空首先失效，沿坡高梯度的反方向阻挡上坡运动。检测支撑面时允许接触，检测实体内部时要求正重叠。沿法线分离或切向移动时忽略 t=0 的重复阻挡。

### 固定步求解

```text
按稳定实体顺序遍历角色，dt = 1/60 秒
  对输入向量限速，delta = clamp_length(intent, max_speed) * dt
  恢复初始轻微交叠，检查 Support 有效性
  循环直到剩余位移低于容差
    找到最近地形接缝，计算当前面上可连续推进的区间
    查询覆盖整段的静态、动态、封闭边候选
    求最早碰撞；同一时刻优先阻挡，按稳定代理 ID 排序
    若碰撞：推进到安全位置，记录接触，投影剩余位移
    若先通过开放接缝：更新 Support 和脚底高度，继续剩余位移
    若没有事件：推进到终点
    保存实际走过的分段轨迹，供触发检测使用
  写回 Transform、Support、actual_velocity，更新空间代理
```

设墙的水平单位外法线为 n，几何命中时间为 t，位移为 d。向墙速度为 −dot(d,n)。仅对正的向墙速度处理阻挡。安全推进比例为 max(0,t−skin/向墙速度)，剩余向量 r 取扣除安全推进后的部分，滑动向量为 r−min(0,dot(r,n))×n。若扫掠已按 skin 膨胀形状则不再退让。两面夹角处依次满足所有接触法线，不能找到可行方向就停止。

例如圆柱从 x=1 沿 +X 移动 5 格，半径 0.25，墙面 x=3.1。几何命中 t=0.37，skin=0.01 时中心停在 x=2.84。沿墙分量继续移动。配置初始上限为 4 次滑动、16 次跨面；到达上限丢弃剩余位移并记录诊断，不能直接跳到终点。

步初轻微穿透用最小分离向量修正，最多 4 次，修正后复核地形和净空。无法恢复时退回同场景最后合法位姿，出生时无合法位置则拒绝实例化。角色间按稳定顺序依次求解，每个角色将其他角色视为当前代理位置的障碍，立即更新自身索引。该策略有顺序偏差，不模拟等质量推挤。首版玩家优先，其他角色按稳定出生路径排序。

## 4. 接触、触发与 QuickJS

### 两条事件通道

- **Contact** 由 move_body 返回，含 actor、other、世界接触点、单位法线、步内时间和阻挡原因。other 可指实体或地形边，脚本接收带类型的引用。原因区分 Solid、Slope、Step、Clearance、Unloaded。接触时间用整个步的比例，多个滑动段换算到同一时间轴。
- **TriggerEvent** 由 triggers 在所有角色求解和父子变换传播后产生。索引先筛选附近角色，再按形状、Y 高度、过滤层及可选 required_surface 精确判断。桥上的钟同时限定高度和 bridge，防止下层误触。

每对 (场景实例、传感器实体、角色实体) 保存一次重叠状态。用当前集合减上一集合得 Enter，反向差集得 Exit。交集只在订阅时发 Stay。连续模式沿求解后的每段轨迹做扫掠，收集区间并合并相邻区间，再根据区间边界产生事件，替代该对的集合差事件。一步内穿过窄门可依次产生 Enter 和 Exit。不得使用穿墙前的期望线段。首版连续模式只支持静态传感器与运动角色。

事件按步号、步内时间、稳定实体对及同对的发生顺序排列。停用或卸载区域发一次 Exit，附 reason 和稳定路径，已失效实体不可再用于 get。整场切换直接清除旧事件。传送门只响应玩家 Enter，出生时已经重叠的门要等首次离开后才启用。

### 每个固定步的协作

| 顺序 | 所有者 | 动作 |
|---|---|---|
| 1 | scene/switch、scene/stream | 提交候选场景和块，安装地形与索引，处理已验证的传送 |
| 2 | app/runtime、script/game | 保存前一位姿，清零 MoveIntent，向脚本投影上步 Support、实际速度、事件和相机水平轴 |
| 3 | game/hooks.before_motion | 游戏读取输入并写 MoveIntent，Rust 校验授权、有限数和速度上限 |
| 3b | sim/animator | 在求解前锁定攻击方向并限制主动移动 |
| 4 | sim/move_body | 按支撑面和空间候选扫掠，写回位姿与碰撞记录 |
| 5 | sim/transform、sim/triggers | 传播位姿，刷新附属传感器，输出触发事件 |
| 5b | sim/animator | 按实际水平速度更新[角色动画](animation.md)，派发本步标记 |
| 6 | game/hooks.after_motion | Rust 当步处理接触、动画命中和门请求。ScriptGame 暂存事件，下一步调用 QuickJS |
| 7 | sim/commands、sim/transform | 提交增删，同步空间代理，更新特效。新实体下一步开始参与碰撞 |

角色位置、Support、Body.actualVelocity 只读。脚本新增 Body 时必须同时提供 Transform 和合法形状。运行时修改挡板开关或传送采用专用延迟命令，校验目标是否激活、可站立及无穿透，失败保留原状态。setEnabled 和 teleport 是拟扩展接口，不要求现有示例 SDK 已支持。

### QuickJS 示例

以下系统用于已有 hero 的场景，替代原有移动系统。相机输入基向量由宿主将镜头右轴与前向投影到 XZ 后正交归一化，input.z 正值表示向前。bindings.hero 在场景激活时解析。场景为主角预先配置 Light，强度初始为 0。钟区激活时点亮，离开时熄灭。示例依赖新增的物理事件投影。

```js
export function register(ecs) {
  ecs.system({
    name: "walk", phase: "beforeMotion",
    read: ["Support"], write: ["MoveIntent", "Light"]
  }, ({ bindings, input, camera, get, patch, events }) => {
    const id = bindings.hero
    const support = get(id, "Support")
    const speed = support ? 3 / Math.max(1, Math.hypot(input.x, input.z)) : 0
    const { right, forward } = camera
    patch(id, "MoveIntent", {
      x: speed * (input.x * right.x + input.z * forward.x),
      z: speed * (input.x * right.z + input.z * forward.z)
    })
    for (const e of events) {
      if (e.actor !== id || e.zonePath !== "bell") continue
      if (e.kind === "Enter") patch(id, "Light", { intensity: 2 })
      if (e.kind === "Exit") patch(id, "Light", { intensity: 0 })
    }
  })
}
```

桥钟触发发生在第 N 步，灯光在 N+1 步更新。即便同一浏览器帧追赶多个模拟步，事件也只交付给紧随的一步。若该步先切换场景，丢弃上一个场景的事件。

## 5. 场景与分块的物理生命周期

1. **构建**：scene/tilemap 生成支撑面、阻挡格及边界描述。scene/build 将手工 surfaces、obstacles 和 zones 分别转为地形面、静态盒与触发实体。盒中心取 (min+max)/2，半尺寸取 (max−min)/2。单独加载 [bridge.json](examples/bridge.json) 时 zones 的 id 直接作为 zonePath，块内对象使用完整路径。
2. **校验**：检查有限高度、正尺寸、坡面边界、链接、父子关系、出生净空与重叠。跨块目标可暂时缺席，保持边界关闭。静态碰撞与渲染网格使用相同的块原点和单位，各自生成独立数据。
3. **激活**：在步首先安装两侧地形和代理，再开放链接，最后发布 ECS 实体。运动需求覆盖圆柱扫掠包围盒及预取余量。未激活的目标返回 Unloaded，运动系统请求预取，不能直接访问加载器。
4. **迁移**：穿过有效接缝后更新 Support，NPC 归属按步末位置迁移。当前支撑面、圆柱覆盖范围与本步轨迹所需的块在步末以前保持占用。玩家停在块边时可能同时占用两块。
5. **卸载**：确认无角色依赖，关闭接缝，清理触发对、代理和 SurfaceId，再销毁实体并释放租约。仍有角色站立时推迟卸载。强制传送先解析目的面，重置前后位姿、速度和触发历史，禁止沿传送路径扫掠。
6. **读档**：记录地图版本、稳定面名和脚底坐标。读档时重新解析面并复核净空。版本变化后若无法匹配则使用命名安全出生点，不沿用旧槽号。桥面角色的脚底阴影始终使用当前 Support，不能再独立查询最高面。

## 6. 验收与诊断

在仓库根目录运行 `python3 docs/examples/check-physics.py`。该脚本验证示例的轴向路线与连接规则、上下坡、同一 XZ 的两种高度、坡度阈值、未激活目标、桥底净空、钟区高度过滤、集合差和一次平墙接触计算。它按示例路线采样，不包含完整扫掠控制器、真实 QuickJS 或流式加载。

| 后续引擎测试 | 通过条件 |
|---|---|
| 斜向撞圆角与双墙夹角 | 不在矩形扩张区域的空角提前卡住，多步静止无抖动 |
| 低梁位于坡中间 | 水平进入时尚有净空，抬升到限制点前停止 |
| 台阶两侧分别略高于与低于阈值 | 按方向独立判断 stepUp 和 snapDown，反向不沿用上坡结果 |
| 一步穿过窄传感器 | 连续模式按序收到一次 Enter 和 Exit，身后被墙隔开的区域不触发 |
| 分块反复加载、角色在边界停留 | 支撑面不失效，旧代数不能命中新块，无重复事件 |
| 不同显示刷新率、相同固定步输入 | 相同模拟步得到相同的面序列和事件顺序 |

调试显示建议同时绘制脚底圆、头顶高度、当前面法线、开放与封闭边、扫掠轨迹和触发体。记录每步候选数、精测数、滑动次数、跨面次数、净空失败和迭代上限命中数。遇到角色穿桥时先核对 Support 与 Y，再检查渲染深度。
