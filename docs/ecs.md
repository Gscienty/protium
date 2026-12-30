# ECS 与 QuickJS 游戏编程接口

[总览](README.md) · [完整游戏脚本](examples/lantern.mjs) · [示例测试](examples/check-lantern.mjs) · [宿主与渲染](script-render.md)

本文定义首版接口契约。Rust 持有权威 World，QuickJS 运行游戏提供的 ES 模块。示例中的 ecs 是引擎注入的 SDK，尚未实现。示例测试只在 Node 中模拟本游戏用到的接口。

## 1. Entity 如何标识一个对象

一个场景一个 World，所有激活分块共享该 World。模板展开、稳定路径与块属实体回收见[场景管理设计](scene.md)。实体是标识，角色的状态分散在以该标识索引的组件列中。以下 Rust 草图说明存储布局。

```rust
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
struct Entity { slot: u32, generation: u32 }
struct Slot { generation: u32, alive: bool }
struct World {
    scene: SceneId,
    slots: Vec<Slot>,
    free: Vec<u32>,
    transforms: SparseSet<Transform>,
    bodies: SparseSet<Body>,
    intents: SparseSet<MoveIntent>,
    // 其余内置组件同样使用类型化列
    custom: BTreeMap<ComponentId, SparseSet<Record>>,
}
struct SparseSet<T> {
    sparse: Vec<Option<usize>>, // slot → dense 下标
    entities: Vec<Entity>,
    values: Vec<T>,
}
```

- spawn 优先使用 free 中的空槽，首次代数为 1。跨脚本边界用不透明字符串 `场景实例号:槽号:代数`，例如 `8:42:3`。场景实例号每次加载都不同，禁止用地图名替代。
- get 先核对场景、槽范围、alive 和代数，再检查 dense 对应的完整 Entity。despawn 删除所有列的记录，交换移除时修正被移动实体的 sparse 索引。随后递增代数并归还槽位，代数耗尽就永久退役该槽。
- 首版父对象销毁时将子对象脱离并保持世界位姿。引用失效不自动指向复用槽的新对象。跨场景存档用稳定逻辑名，在载入后重新解析。
- query 选最短的必需列，逐项检查其他列。脚本收到按数值槽号排序的 ID 数组，避免交换移除改变脚本顺序。查询不要求每个实体都带 ScriptBinding。该组件只用于地图命名绑定或限定脚本作用域。

## 2. Component 如何定义和操作

一个实体每种组件最多一份。内置表由 Rust 提供，脚本在 register 阶段声明带命名空间的游戏数据。注册表将名称映射到 ComponentId，保存字段顺序、类型、可写规则和校验器。自定义 Record 依 schema 顺序存放字段值，首版不支持函数、嵌套对象或任意 JS 引用。

```js
ecs.component("game.Player", { score: "u32", won: "bool" })
ecs.component("game.Glow", { ticks: "u32" })
```

| 组件 | 数据 | 写入规则 |
|---|---|---|
| Transform | x、y、z，世界单位 | 创建时初始化，带 Body 的角色移动由 Rust 求解，脚本只读 |
| Body | 运动类型、速度与坡度限制 | radius、height 是[角色碰撞体简写](physics.md)，要求同时存在 Transform |
| Collider、Trigger | 形状、偏移、过滤层 | 创建时验证，运行中禁止直接改变物理索引 |
| Support | 支撑面、接触点、法线 | 求解器写，脚本只读 |
| MoveIntent | x、z，单位为格/秒 | 系统写目标速度，宿主限速。每步投影前清零，未写入时停止 |
| Animator、AnimationPose | 状态、冷却、片段帧号、朝向 | 由[动画系统](animation.md)推进，脚本只读 |
| SkillIntent | skill、x、z | 启用[战斗系统](combat.md)时由脚本请求技能，Rust 验证并转为动作 |
| Combatant、SkillBook、BuffSet、HurtBox | 生命、资源、冷却、状态、受击区域 | 从授权模板初始化，脚本只读 |
| AnimationIntent | action、faceX、faceZ | 每步清零，脚本只写动作请求和世界朝向 |
| Sprite | atlas、frame | 创建指定图集，无 Animator 时可改帧名，必须存在于已加载图集；示例未挂 Animator |
| Light | intensity | 示例默认点光源，强度有限且非负，要求 Transform |
| game.* | u32、f32、bool、string、entity | 声明后方可用，整数检查范围，浮点检查有限性，entity 校验场景及代数 |

| SDK 操作 | 语义和可见时间 |
|---|---|
| spawn(bundle) | 创建带完整组件集合的实体，返回本批临时票据。start 在候选场景内提交，普通系统在步末提交 |
| query(...types) | 返回同时含全部所列组件的实体，不含本步待创建实体 |
| get(id, type) | 返回只读值副本，缺组件返回 null，过期 ID 报错 |
| patch(id, type, fields) | 合并指定字段，要求组件已存在。本次调用和后续系统立即读到新值 |
| add(id, type, value) | 步末新增完整组件，重复添加报错 |
| remove(id, type) | 步末删除已有组件。删除后必须仍满足其他组件的前置条件 |
| despawn(id) | 步末销毁。此前仍出现在查询中，重复销毁或同时增删其组件视为批次冲突 |

临时票据仅用于下一步的 Spawned 事件匹配，不能作真实 ID 使用。启动时可直接用组件查询定位新角色。场景加载顺序为注册 schema → 构建地图实体 → 执行 start → 验证创建命令并设置前后位姿 → 等待资源就绪 → 切换。start 只运行一次，失败则释放候选场景。

## 3. System 如何注册、排序和调度

Rust 固定系统负责碰撞、变换和动画。脚本系统是一个同步函数及其访问声明。首版只开放 beforeMotion 这一个每步阶段，避免在物理求解期间多次跨 WASM 调用。注册入口为 `export function register(ecs)`。

```js
ecs.system({
  name: "move", phase: "beforeMotion", after: ["collect"],
  read: ["game.Player"], write: ["MoveIntent"]
}, ({ query, get, patch, input }) => {
  for (const id of query("game.Player", "MoveIntent")) {
    const speed = get(id, "game.Player").won ? 0 : 3
    patch(id, "MoveIntent", { x: input.x * speed, z: 0 })
  }
})
```

1. register 同步声明组件、一个可选 start 和多个 system。JS 保存函数，返回纯数据描述符给 Rust。注册后冻结，拒绝异步回调、重复名称、未知阶段或组件。
2. `after: ["A"]` 表示 A → 当前系统。Rust 建立有向图，检测缺失前驱、自依赖和环。用拓扑排序，每次从就绪节点选注册序号最小者。排序只在场景准备时执行一次，结果发给 JS 调度器。
3. write 隐含 read。若两个系统访问同一组件且至少一个写入，要求存在显式先后路径，否则报告系统名与冲突组件。structural 单独声明 spawn、despawn、add:类型、remove:类型，结构修改不参与同一步读写排序，提交前检查具体实体冲突。
4. 每步按排序串行执行。上下文包含 tick、dt、input、events、bindings、camera 和上表操作。每个回调结束即撤销其访问权限。输入轴范围为 [-1,1]，dt 默认 1/60 秒。事件是上一固定步生成的只读数组，运行多个系统也不会重复出队。
5. 游戏不能自行调用下一步、渲染或浏览器计时器。暂停时不推进脚本时间，追赶三步就依次执行三轮。脚本错误时丢弃本步脚本写入和结构命令，重置移动意图，停用故障上下文，保留引擎调度。

## 4. 一次 QuickJS 调用如何操作 Rust 世界

```mermaid
sequenceDiagram
    participant R as Rust Runtime
    participant W as ECS World
    participant Q as QuickJS SDK
    R->>W: 读取声明字段和上步事件
    R->>Q: tick(InputBatch)
    Q->>Q: collect → move → light → glow
    Q-->>R: 按系统分组的命令
    R->>R: 校验权限、类型、实体和结构冲突
    R->>W: 应用字段修改
    R->>W: 动作锁定、运动求解、触发器检测
    R->>W: 采样动画，处理命中事件
    R->>W: 提交实体和组件增删
    R->>W: 更新变换与特效
```

SDK 的 tick 是宿主入口，游戏只导出 register。Rust 根据访问声明的并集生成只读投影，JS 用本步临时修改表实现先写后读。get 先读修改表，再读投影；patch 合并字段并记录命令。全步只跨桥往返一次。字段修改和结构命令按系统标记，Rust 重新核对注册权限；首版只面向受信任的项目脚本。

例如一次右移的精简返回值如下。scene 和 tick 必须匹配当前调用。Rust 在写入前用临时组件集合预演整批增删，预留新槽并检查资源引用。校验通过后才应用字段修改。脚本阶段结束到步末之间，原生系统不得绕过同一命令队列销毁实体或改变其组件集合。

```json
{"scene":"8","tick":15,"systems":[
  {"name":"move","commands":[
    {"op":"patch","id":"8:42:3","type":"MoveIntent","fields":{"x":3,"z":0}}
  ]}
]}
```

| 实现位置 | 职责 |
|---|---|
| sim/world、sim/components | 实体分配、类型化列、自定义列、查询 |
| sim/commands | 预演结构变更、票据映射和步末提交 |
| script/protocol | schema、系统描述符、输入投影和命令编码 |
| script/game | 验证注册表、编译调度顺序、构建投影、校验批次，接入 Game 钩子 |
| web/quickjs + 配套 JS SDK | 持有上下文、回调、临时修改表与序列化入口，负责中断与释放 |
| app/runtime | 控制时钟、切换场景，依次驱动脚本、原生系统和资源回收 |

## 5. 完整示例：收集萤火虫，点亮路灯

[游戏入口 lantern.mjs](examples/lantern.mjs) 包含所有注册、创建、操作和胜利逻辑。场景提供 y=0 的平地、固定相机、空白实体列表、方向输入、hero 图集的 idle/walk/cheer/shine 四帧，以及 effects 图集的 firefly 帧。示例默认只有一个玩家和一盏灯。沿正 X 移动，收齐三只萤火虫后角色停止，灯亮起，角色闪光一秒。

| 注册顺序 | 系统 | 依赖 | 可观察结果 |
|---|---|---|---|
| 1 | collect | 无 | 读取步初位置，距离不超过 0.25 格时加分并排队销毁萤火虫。第三次收集排队增加 Glow |
| 2 | move | collect | 当步读到 won，立即把速度设为零 |
| 3 | light | collect | 当步读取胜利状态，强度从 0 变为 2 |
| 4 | glow | move | 下一步才能查询到 Glow。覆盖 move 的精灵帧，倒计时 60 步后移除组件 |

在仓库根目录运行 `node docs/examples/check-lantern.mjs`。测试使用单轴无障碍移动，验证实体数量从 5 降到 2、分数为 3、角色停下、路灯点亮与倒计时结束。它不验证真实宿主、碰撞、图集或画面。

引擎实现时还需覆盖四个反例：销毁后复用槽位，旧 ID 必须失效；两个系统互相 after，注册必须失败；移除仍被 Body 依赖的 Transform，整批拒绝；最后一个系统抛出异常，前面系统的修改不可落入 World。
