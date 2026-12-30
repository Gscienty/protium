# 战斗系统设计

[架构总览](README.md) · [战斗配置](examples/combat.json) · [QuickJS 脚本](examples/combat.mjs) · [Node 验证宿主](examples/check-combat.mjs)

首版目标是单机、60 Hz 固定步的 HD-2D 即时战斗。游戏项目选择是否注册这组 Rust 系统，提供技能表、阵营和数值规则。QuickJS 决定要做什么，Rust 在固定步内验证、命中和结算；表现层只读取结果。普通攻击也是 Skill，近战与远程共享施放、伤害和状态处理。

## 1. 模块与数据流

```mermaid
flowchart TD
    Q[QuickJS / AI] -->|SkillIntent| S[combat/skill]
    S -->|授权动作| A[sim/animator]
    A -->|Melee| H[combat/hit]
    A -->|Cast| P[combat/projectile]
    W[空间索引与碰撞] --> H
    W --> P
    H --> D[combat/damage]
    P --> D
    B[combat/buff] -->|周期伤害| D
    D -->|状态申请| B
    D --> E[CombatEvent]
    E -->|下一步| Q
    E --> V[音效、特效、数字与 HUD]
```

图中箭头表示数据传递。[模块表](modules.md)列出源码依赖。combat/resolve 负责调用顺序，buff 产出 DamageRequest，damage 产出 BuffRequest，两者只读写各自输入输出，不直接互调。组件类型集中在 combat/types，内置 ECS 列依赖这些纯数据类型，不引用执行系统。

| 存放位置 | 内容 | 生命周期 |
|---|---|---|
| assets/store | CombatSet，含 SkillDef、HitBoxDef、DamageDef、BuffDef、ProjectileDef、阵营和表现表 | 同一版本跨实体共享 |
| ECS World | Combatant、SkillBook、SkillIntent、Cast、HurtBox、BuffSet、Projectile | 实体独享，技能书包含可用技能及各自冷却 |
| combat/resolve | 步内请求、命中记录、死亡队列和事件 | 每个固定步复用临时区；跨步去重记录随动作或投射物存活 |
| 游戏持久状态 | 经验、掉落、任务进度、需要跨场景保留的生命与状态 | 使用稳定角色 ID，不保存旧 World 的 Entity |

## 2. 关键类型

以下 Rust 草图省略序列化、版本句柄和错误类型。文件中使用逻辑名，加载后转换为 CombatSet 内的局部 ID。动作、投射物和持续效果各自持有来源版本的租约，更新配置不会改变已发出的火球。

```rust
struct Combatant {
    team: TeamId, hp: u32, max_hp: u32, mana: u32, max_mana: u32,
    power: u32, armor: u32, fire_resist_bp: u16, shield: u32,
}
struct SkillDef {
    action: Action, state: StateId, mana: u32, cooldown: u32,
    marker: MarkerKind, delivery: Delivery,
}
enum Delivery {
    Melee { hit_box: HitBoxId, damage: DamageId },
    Launch { projectile: ProjectileId },
}
struct SkillBook { ready_at: BTreeMap<SkillId, u64> }
struct SkillIntent { skill: Option<SkillId>, aim_xz: Vec2 }
struct Cast {
    id: CastId, skill: SkillId, started: u64, play_id: u64,
    facing: Vec2, offense: OffenseSnapshot, fired: bool,
}
```

CastId 由 SceneId、带代数的施法实体和单调递增的施放序号组成。Cast 保存起手时的阵营、攻击力和技能版本；命中时读取目标当前防御、护盾和阵营。释放后施法者死亡不会让在途火球失去伤害来源。来源实体失效时只用稳定身份归属，不按复用槽号发奖励。

```rust
enum HitShape {
    Sector { range: f32, half_angle_deg: f32 },
    Circle { radius: f32 },
    Box { half_extents_xz: Vec2 },
}
struct HitBoxDef { shape: HitShape, min_y: f32, max_y: f32, line_of_sight: bool }
struct HurtBox { radius: f32, height: f32, offset_y: f32 }
struct HitRecord { cast: CastId, pulse: u32, victim: Entity, point: Vec3 }
struct Projectile {
    cast: CastId, definition: ProjectileId, position: Vec3,
    velocity: Vec3, expires_at: u64, remaining_hits: u16,
    victims: BTreeSet<Entity>, offense: OffenseSnapshot,
}
```

| 类型 | 空间语义与责任 |
|---|---|
| Collider | 物理实体，决定走路、滑墙和阻挡。角色可被选中却没有实体阻挡 |
| Trigger | 非阻挡区域，负责门、机关和持续重叠事件 |
| HitBox | 主动攻击区域，绑定一次标记或脉冲。挥剑只在命中步构造查询，不生成常驻实体 |
| HurtBox | 被攻击区域，默认竖直圆柱。首版每实体一个，可与碰撞半径不同。无 HurtBox 的装饰不参与受击 |
| Projectile | 有独立生命周期的 ECS 实体，位置是弹体中心，按扫掠更新，无贴地 Support。每步同步 Transform 供提取 |

```rust
struct DamageDef {
    element: Element, base: u32, power_bp: u32, on_hit: Option<BuffId>,
}
struct DamageRequest {
    key: HitKey, source: SourceRef, target: Entity, definition: DamageId,
    offense: OffenseSnapshot, point: Vec3,
}
struct DamageResult { absorbed: u32, hp_lost: u32, killed: bool }
struct BuffDef {
    duration: u32, period: Option<u32>, damage: Option<DamageId>,
    policy: StackPolicy, max_stacks: u16,
}
struct BuffInstance {
    id: BuffInstanceId, definition: BuffId, source: SourceRef,
    stacks: u16, expires_at: u64, next_tick: Option<u64>, offense: OffenseSnapshot,
}
```

DamageRequest 是一次申请，DamageResult 是已提交的结果。BuffSet 同时容纳增益和减益。每个状态用来源、目标和定义定位，刷新保留实例号，移除再添加则使用新号。周期伤害键为 (BuffInstanceId, 脉冲序号, 目标)，不会与原技能直接命中冲突。

## 3. 施放流程与动画对接

[角色动画配置](examples/hero-animation.json)提供动作时长、朝向锁定和 Melee / Cast 时间标记。[战斗配置](examples/combat.json)决定费用、冷却、命中形状、投射物和伤害。启用战斗时，忽略动画示例里的伤害、射程、投射物数值和自带冷却。SkillBook 是唯一冷却来源，Animator.skillReady 如需保留，投影自对应技能。角色交给战斗控制后禁止脚本直接提交 attack 或 skill 类型的 AnimationIntent。

| 项目 | slash 普通攻击 | fireball 火球 |
|---|---|---|
| 动作与时长 | Attack，24 步 | Skill，36 步 |
| 费用与冷却 | 0 蓝，24 步 | 8 蓝，120 步 |
| 生效点 | age=8 的 Melee | age=18 的 Cast |
| 作用方式 | 朝向前方的 90° 扇形，一次 | 生成一枚 ember，下一步开始移动 |
| 后续 | 动作播完解除锁定 | 投射物命中后附加 burn |

1. **请求**。每步清空 SkillIntent。玩家输入和 AI 都只能请求角色持有的技能。脚本示例同时按下两个键时只请求火球，被拒绝不自动改成普攻。零向量沿上次有效朝向，有方向时归一化并转成世界 XZ。
2. **预检**。校验来源仍存活、技能已装备、无禁止标签、当前动作允许转移、资金足够、tick ≥ ready_at，且所需动画状态和标记可用。拒绝时发送 CastRejected 和原因，不扣蓝、不启动冷却、不锁移动。
3. **提交**。Rust 同一步确认动画能进入目标状态，再原子地扣蓝、设 ready_at = T + cooldown、生成 Cast 并记录 Animator.play_id。先于物理求解锁住主动移动，仍允许碰撞修正。施放期间丢弃新的动作请求。空挥也消耗冷却。
4. **标记**。动画系统在物理求解后采样。只接受来自相同场景、实体、play_id 和预期种类的标记，且 fired 为假。先置 fired 再生成查询或派生实体，重复或过期标记直接丢弃。镜头外照常推进。
5. **退出**。动作完成释放 Cast。命中前被眩晕或死亡中断时无效果，费用和冷却不返还。已发出的弹体独立存活。整场切换清理未结算的会话和弹体。首版只支持一个玩法标记，未来多段攻击按 pulse 区分命中集合。

## 4. 固定步顺序和同时命中

| 阶段 | 执行系统 | 数据变化 |
|---|---|---|
| 步首 | scene、buff | 提交切场，移除到期效果，重算属性和控制标签，收集到期脉冲 |
| 输入 | QuickJS beforeMotion、AI | 读取上步事件，写 MoveIntent、SkillIntent |
| 动作 | skill、animator 前置 | 验证请求，扣蓝和锁向，生成或取消 Cast |
| 物理 | move_body、transform、triggers | 解算实际位置，刷新 HurtBox 代理并保留步初位置 |
| 命中 | animator 后置、hit、projectile | 消费本步标记，收集近战和已有弹体命中，新弹体只排队 |
| 结算 | resolve、damage、buff | 合并周期和直接命中，结算护盾和生命，处理死亡与新增状态 |
| 收尾 | Game.after_motion、commands、fx | 交付事件，步末创建或销毁实体，投递表现请求，保存下步脚本事件 |

候选命中基于结算前快照统一产生。按目标稳定 ID、周期优先于直接伤害、来源稳定 ID、施放或状态序号、脉冲号排序。该顺序决定护盾消耗和击杀归属。已产生的攻击即使来源在同一步死亡仍有效，允许同归于尽。目标生命首次降到 0 时立即标记死亡，后续对该目标的申请跳过。新增状态在本步所有伤害处理后应用，仅授予仍存活的对象。控制标签从下一步参与输入和移动。

## 5. 命中判定

### 普通攻击与 HitBox

1. 取求解后的攻击者脚底位置和锁定的世界朝向，构造扇形及竖直区间。按包围盒查询 [sim/spatial](physics.md) 中单独的 HurtBox 代理。代理覆盖圆柱半径，不能只按中心点入桶。
2. 过滤自己、已死亡、无效代数、同阵营、不可选中对象。阵营关系使用配置中的有向敌对表。要求攻击的 [脚底+minY, 脚底+maxY] 与受击区间有正长度重叠。
3. 在 XZ 平面求目标圆心到实心扇形的最短距离。角度范围内取 max(0,中心距−射程)，范围外取到两条有限半径边的最短距离。距离不大于 HurtBox 半径才命中。这样圆柱边缘探入扇形也可受击。圆形用半径和，旋转矩形先逆旋转到局部坐标再做圆盒检测。
4. 开启视线要求时，在重叠高度中点，从攻击者向目标圆柱最近点发线段查询，过滤自身和目标。墙、桥墩、桥板可遮挡；Trigger 和装饰物不遮挡。桥上、桥下先以 Y 区间排除，坡道两侧不强制 SurfaceId 相同。
5. 按 (CastId, pulse, 目标完整 Entity) 去重后提交 DamageRequest。挥剑可击中多个敌人，每个敌人最多一次。不要把每个渲染帧、物理代理或 HurtBox 部位分别当成独立伤害。

### Projectile

- 在 Cast 标记步末按脚底 + (0,0.8,0) 创建 ember，半径 0.12、速度 6 格/秒，方向由 Cast 锁定。无重力的直线弹道每步前进 0.1 格，从创建后第 1 步至第 90 步包含首尾，最后一次扫掠之后到期。出生点在墙内时按立即撞墙处理。
- 使用起终点并集按半径扩张查询。静态物体测球与盒的连续接触，包含边和圆角；移动目标用相对位移扫掠球与竖直受击圆柱。可先算保守包围区间，再对区间内球心到有限圆柱的最小距离做精测。处理高度和端盖，不能只测终点或无限高圆柱。若目标有多段滑动轨迹则按共同时间区间逐段计算。
- 按最早命中时间处理，等时优先墙体，再按目标稳定 ID。忽略发射者和友方。穿透型在一次扫掠中顺序处理剩余目标，跨步保存已命中集合。示例 maxHits=1，首次有效接触后排队销毁。无敌目标吸收弹体但不扣血。
- 弹体脱离摄像机仍然模拟。分块边界前请求预取，未激活区域作为封闭边界并消除弹体，不能穿过未加载墙体。长距离投射物预取规则和移动角色分开配置。

## 6. 伤害、Buff 与死亡

采用整数数值和万分比，计算中间值用受检宽整数。基础伤害和属性为非负值，抗性限定在 0–10000。首版没有暴击、随机浮动、最低保底和负伤害治疗。

```text
raw       = base + floor(power × powerBp / 10000)
physical  = max(0, raw − armor)
fire      = floor(raw × (10000 − fireResistBp) / 10000)
amount    = 按元素选择上述一种结果
absorbed  = min(shield, amount)
hpLost    = min(hp, amount − absorbed)
shield   -= absorbed
hp       -= hpLost
```

命中后先查无敌和免疫，再执行以上公式。DamageApplied 分开报告 absorbed 和 hpLost，伤害统计只用实际扣血。免疫输出 Immune。只有 hpLost > 0 且目标存活时申请 onHit。周期效果首版禁止递归附加状态，以防同一步反复触发。

| Buff 规则 | 行为 |
|---|---|
| refresh | 同来源同定义延长到当前步 + duration，保留下一脉冲时间，不补发首跳 |
| stack | 同来源层数加一，截断到 maxStacks，刷新持续时间。周期基础量按层数放大 |
| independent | 每次独立计时；达到上限移除最早实例，按实例号打破平局 |
| 控制和属性 | stun 阻止起手并取消未发出的动作，root 禁止主动移动。属性从基础值重算，先平加再乘万分比，移除时不靠逆运算恢复 |
| 清除 | 到期、驱散、死亡或切场时移除，停止相关持续特效。驱散不撤回已结算伤害 |

状态在 T 步末添加，到期步 T+duration 在脉冲检查前移除。首次脉冲为 T+period，后续每次加 period，严格小于到期步。示例 burn 在 50 步附加，持续 91 步，80、110、140 各扣 4，若仍活着则 141 步到期。重复刷新不改变下一跳。不同施法者分开计时。

死亡仅发送一次 Died，附有效击杀来源、位置和稳定目标 ID。立即禁用施法和受击，步末注销空间代理。示例直接销毁目标；带死亡演出的游戏可保留纯表现实体。掉落和奖励按死亡事件 ID 去重，不能等死亡动画播放完才记账。

## 7. QuickJS、场景和渲染器

[combat.mjs](examples/combat.mjs) 直接实现 register(ecs)。宿主解析 [combat.json](examples/combat.json) 的 animation 相对路径，在 start 中提供 config 和 animation。该脚本替代 hero-animation.mjs，不能同时生成两名玩家。示例使用平地、+X 为画面右方、固定相机和一个无 AI 的木桩。完整场景接入时将两套组件放到 Prefab，移除脚本里的重复 spawn。

- ECS 创建入口仅允许实例化经宿主验证的角色模板。Combatant、SkillBook、HurtBox、BuffSet 等初始化后只读。脚本可提交 SkillIntent 和 MoveIntent，不能指定伤害、修改 HP、伪造标记或自行生成已授权弹体。角色未提供 BuffSet 时由宿主补空集合。
- Rust 当步消费动画标记。脚本下一固定步接收 type=Combat 的事件，可能包括 CastRejected、CastStarted、DamageApplied、BuffApplied、BuffRemoved 和 Died。事件包含 tick、唯一 ID、来源、目标和相应结果。目标已销毁时用事件中的稳定信息，禁止对失效引用调用 get。示例只更新 game.Score。
- 技能表现引用 visuals 表，示例把火球和灼烧表示为橙色点光源。后续可换成 Sprite、ParticleEmitter 或 Trail。投射物位置走普通 Transform 插值，受击闪白由 Sprite 色调覆盖，飘字由 WorldLabel 或 UI 读取事件快照。一次性特效按事件 ID 消费，持续特效绑定 BuffInstanceId。GPU 资源缺失时跳过表现，仍然结算战斗。
- 场景常驻租约包含技能表、角色动画和必要视觉依赖。切场销毁投射物，清空旧事件与锁定。要跨场景保存时记录稳定角色名、HP、蓝量、剩余冷却和可保留状态的层数与下一跳偏移，禁止直接复制旧 tick 或 Entity。

## 8. 可复现的练习场

在项目根目录执行 `node docs/examples/check-combat.mjs`。脚本读取战斗与动画配置，实际调用 QuickJS 游戏脚本导出的注册函数，在 Node 模拟宿主上运行一次战斗。

| 固定步 | 操作或事件 | 木桩 HP | 玩家蓝量 |
|---|---|---:|---:|
| 0 | 玩家在 (1,0,2) 面向 +X，向 (2.1,0,2) 的木桩挥剑 | 40 | 16 |
| 8 | 10 点物理基础伤害减 2 点护甲，重复候选被去重 | 32 | 16 |
| 24 | 开始施法，冷却截止步为 144 | 32 | 8 |
| 42 | Cast 标记生成 ember | 32 | 8 |
| 50 | 球心移动到接触距离，造成 20 点火伤并附加灼烧 | 12 | 8 |
| 60 | 冷却期间重试，拒绝且不扣蓝 | 12 | 8 |
| 80、110、140 | 灼烧依次结算 | 8、4、0 | 8 |
| 141 | 脚本读到死亡事件，累计实伤 40、击杀 1、拒绝 1 | 0 | 8 |

验证宿主只覆盖双实体、静止目标和水平直线弹道。它额外检查了友方、身后、跨层、模拟墙遮挡及火抗公式。真实 ECS、QuickJS WASM、三维连续碰撞、场景切换与画面仍需集成测试。优先补测同一步互杀、护盾全吸收、刷新不重置脉冲、前摇被打断、穿透去重和卸载旧实体后的迟到事件。
