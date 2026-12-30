# HD-2D 角色动画系统

[总览](README.md) · [角色配置](examples/hero-animation.json) · [QuickJS 游戏脚本](examples/hero-animation.mjs) · [Node 验证宿主](examples/check-animation.mjs)

目标是让同一个角色在八个方向上站立、行走、挥剑和施法。攻击判定跟随固定模拟步，即使浏览器跳过某一张画面，命中仍按时发生。首版用离散像素帧，整身独占一个动作轨道。骨骼动画、上半身混合和根运动不在首版范围内。

启用[战斗系统](combat.md)后，SkillBook 取代动画示例的冷却时钟，技能定义提供费用、命中形状、伤害和投射物参数。动画只提供播放约束与标记时机。以下独立动画示例保留本地规则用于单独验证。

## 1. 定义与所有权

| 概念 | 存放位置 | 职责 |
|---|---|---|
| Animation | assets/format、assets/store | 可复用角色动画资源，关联图集版本、方向规则、片段集合和状态机 |
| AnimationClip | Animation 内的命名子资源 | 定义各帧持续步数、循环方式和时间标记。八个方向共用一条时间轴 |
| AnimationStateMachine | Animation 内只读定义 | 状态到片段映射、转移条件、优先级、移动限制与技能冷却 |
| Animator | sim/components，每个角色一份 | 持有播放状态、游标、循环次数、播放序号、世界朝向与冷却截止步 |
| AnimationIntent | ECS 每步输入 | 脚本请求动作和朝向。每步清空，不携带帧号或伤害结果 |
| AnimationPose | ECS 每步输出 | 保存本步用于呈现的片段、帧序号和朝向。只读，不保存 GPU 对象 |
| AnimationEvent | 固定步事件队列 | 描述本步跨过的标记，按接收者分发给玩法、音频、粒子和脚本 |

```rust
struct Animation {
    atlas: AssetVersion, directions: DirectionSet,
    clips: Vec<AnimationClip>, machine: AnimationStateMachine,
}
struct AnimationClip {
    first_column: u16, frame_ends: Vec<u32>,
    looping: bool, markers: Vec<Marker>,
}
struct AnimationStateMachine {
    initial: StateId, states: Vec<StateDef>, transitions: Vec<Transition>,
    start_speed: f32, stop_speed: f32, skill_cooldown_ticks: u32,
}
struct Animator {
    animation: AssetVersion, state: StateId, age: u32,
    play_id: u64, cycle: u64, facing_xz: Vec2, skill_ready_at: u64,
}
struct AnimationIntent { action: Action, facing_xz: Vec2 }
struct AnimationPose {
    animation: AssetVersion, clip: ClipId, frame: u16, facing_xz: Vec2,
}
struct AnimationEvent {
    actor: Entity, scene: SceneId, tick: u64, play_id: u64,
    cycle: u64, marker_index: u16, facing_xz: Vec2, kind: MarkerKind,
}
```

同一资源可以供多个 NPC 使用，各自的 age 和 play_id 完全独立。每次进入状态递增 play_id，并重置 age、cycle。循环回绕只增加 cycle。AnimationPose 保存采样结果，因此最后一步即使已为下一步切回 Idle，渲染仍能读取攻击的末帧。

### 模块协作

```mermaid
flowchart LR
    Q[QuickJS] -->|AnimationIntent / MoveIntent| A[sim/animator 前置]
    A -->|移动约束| M[sim/move_body]
    M -->|实际速度与支撑面| B[sim/animator 后置]
    B --> P[AnimationPose]
    B --> E[sim/anim_events]
    E --> G[Game.after_motion]
    E --> F[音频和粒子]
    G -->|下一步事件| Q
    P --> V[view/animation]
    C[相机水平轴] --> V
    V --> R[render/extract]
```

前置和后置是同一个 Rust 系统的两个入口。前置处理本步动作和锁定，后置根据移动结果选片段并推进一次时间。view/animation 只做方向和图集查找。每个渲染帧可以提取零次或多次，提取不改变角色状态，也不发出事件。

## 2. 资源格式与导入

[hero-animation.json](examples/hero-animation.json) 是独立示例包，包含图集切分规则、片段、状态机、投射物参数和 actor 启动数据。构建器按以下规则拆分。

1. 将 hero-actions.png 注册为 sRGB、nearest、单 mip 的 Texture。按 atlas.id 生成 SpriteAtlas，依赖该图片和 [assets.json](examples/assets.json) 中的 lit 着色器。每个格子为 48×64 像素，脚底锚点 (24,56)，32 像素对应一格。未裁剪时 trim 为零。
2. 图片宽 960、高 512，20 列 × 8 行。方向依次为 S、SW、W、NW、N、NE、E、SE。每帧名称按片段名、方向和片段内序号拼接，例如 slash_E_2。其列为 8+2，行为 6，对应矩形 [480,384,48,64]。逐帧采用绝对格坐标，避免跨行错位。
3. 将配置 id 注册为 Animation，硬依赖图集。actor 属于示例启动参数，不作为动画资源的反向依赖。场景或 Prefab 引用 Animation，资源租约自动覆盖图集、纹理、Shader。脚本只有在资源已注册且启动参数可用时才能创建角色。
4. 将字符串状态和片段名解析成局部 ID。ticks 求前缀和生成 frame_ends。已有图集的毫秒时长可按累计时间乘 60/1000 后四舍五入得到结束步，若相邻结束步相等则拒绝并要求调整。角色 Animation 有独立时长时以该配置为准。
5. 验证 tickRate 与模拟频率一致、帧时长为正整数、所有方向齐全、矩形及锚点合法、事件满足 0 ≤ at < 总时长、事件载荷有效、引用存在、初始状态可达、非循环状态有完成出口。拒绝同一条件同一优先级的歧义边。循环状态间的正常往返合法。

配置中的 attackPressed 和 skillPressed 是动作映射后的按下边沿，由宿主提供。示例假设平地、初始相机右轴 +X、前向 −Z、已注册 lit 和图集；没有附图片、音效、可运行的 WASM 引擎或完整战斗项目。

## 3. 状态机与固定步

```mermaid
stateDiagram-v2
    [*] --> Idle
    Idle --> Walk: 实际速度达到 0.10
    Walk --> Idle: 实际速度降到 0.05
    Idle --> Attack: attack
    Walk --> Attack: attack
    Idle --> Skill: skill 且冷却完成
    Walk --> Skill: skill 且冷却完成
    Attack --> Idle: 24 步完成
    Skill --> Idle: 36 步完成
```

| 状态 | 图集列，从 0 开始 | 帧持续步数 | 事件与退出 |
|---|---|---|---|
| Idle | 0–1 | 30、30 | 60 步循环，保持最后朝向 |
| Walk | 2–7 | 每帧 6 | 36 步循环，第 6、24 步交替发出左右脚事件 |
| Attack | 8–13 | 4、4、3、3、4、6 | 4 挥剑，8 近战判定，23 为最后一步 |
| Skill | 14–19 | 6、6、6、4、6、8 | 0 蓄力，18 发射，35 为最后一步 |

**状态机按阶段检查条件。** 前置只接受 skill 和 attack。先过滤来源状态、冷却和授权，再按 priority 从高到低选一条。技能和攻击同时按下时，可用技能优先，否则退回普攻。攻击与技能锁定时忽略新指令，不缓存连招，不因按住键重复进入。受击、死亡等若后续加入，应有独立高优先级中断，并取消旧动作尚未发出的标记。

**每个固定步的顺序如下。**

1. 读取上一固定步输出，清零意图，调用 QuickJS beforeMotion 一次。Animator 给脚本投影 state、lockMotion 和 skillReady。冷却由 Rust 比较当前步与 skill_ready_at，不能信任脚本自行声明就绪。
2. 前置入口接受合法动作。用非零意图更新世界朝向，再锁定本次动作朝向。Attack 和 Skill 将 MoveIntent 置零，保留碰撞校正能力。技能在进入步 T 设置 skill_ready_at = T + 120。
3. 物理求解、传播位姿、检测 Trigger。取实际水平速度长度，忽略沿坡的 Y 分量。未锁定角色在速度 ≥ 0.10 时走路，≤ 0.05 时站立，中间区间维持原状态。被墙完全挡住时停止脚步，沿墙滑动时按实际位移方向走。传送和穿透恢复位移不计入步行速度。
4. 后置入口处理 moving 或 stopped。当前 age 从 0 开始，取第一个 frame_end > age 的帧，写入 AnimationPose。按配置顺序输出 at == age 的标记，再把 age 加一。循环到末尾时回到 0，非循环完成时走 finished 边，为下一步进入 Idle。完成时不再采样第二个片段。
5. Rust after_motion 收到本步接触、触发和动画事件，结算玩法并排队结构命令。应用增删后更新附属特效；新实体先采样初始静态姿态，在下一固定步才处理 age=0 事件。ScriptGame 将只读事件转交下一次脚本调用。

例如第 100 步开始攻击，100–103 显示第 0 帧，104 发出 Swing，108 发出 Melee，123 显示第 5 帧，124 可接受新动作。即使浏览器从第 106 步直接显示第 110 步，模拟仍逐步经过 108。若时钟放弃追赶积压，动画不额外跳步。暂停期间冷却和动画同步停止。

## 4. 八方向行走与视觉采样

角色朝向为世界 XZ 单位向量，零输入维持上一次朝向。相机旋转只影响图集行，不改变伤害方向。将 facing 投影到相机在地平面上的正交轴上，得 screenX = dot(facing,right)、screenDown = −dot(facing,forward)。

```text
angle = atan2(-screenX, screenDown) * 180 / π
index = floor(angle / 45 + 0.5).rem_euclid(8)
```

从画面向下的 S 行起，每 45° 切换一次。若与上一行中心的最短角差仍 ≤ 22.5° + 5°，则保持上一行。迟滞值按相机和实体分别缓存在表现层，切场、镜头瞬移和实体销毁时清理。首次采样直接选最近方向。四方向资源可用同一算法将步宽改为 90°，首版八方向不自动镜像持武器角色。

转向只改变图集行，不能重置 age。攻击和施法期间固定世界朝向，换镜头仍按新视角选行。像素精灵不在相邻帧间混色。位置使用渲染插值，帧离散采样，锚点使用图集 pivot 与 trim。缺帧时记录动画版本及帧名，回退到占位帧，不能停止模拟。主绘制与阴影共用同一个 SpriteInstance。

## 5. 动画事件及玩法边界

事件唯一键为 (SceneId, Entity 含代数, play_id, cycle, marker_index)。单步先按稳定实体顺序，再按标记索引投递。事件消费者独立去重。循环中的下一次脚步有新 cycle。离屏只影响渲染提取，不能因此丢掉游戏事件。

| 标记 | Rust 当步处理 | QuickJS 下一步可见的结果 |
|---|---|---|
| Footstep | 按 Support 选择脚步音和尘土，非移动时跳过 | 更新脚步统计 |
| Swing | 发挥剑声和拖尾请求 | 更新挥剑统计 |
| Melee | 交给游戏战斗规则执行一次扇形查询 | 可收到标记及独立的伤害结果 |
| Charge | 在角色挂点创建蓄力特效，记录所属 play_id | 可显示施法反馈 |
| Cast | 终止蓄力，按锁定朝向创建 ember 投射物一次 | 更新施法统计，不能重复生成投射物 |

**近战。** 示例规则从本步角色脚底位置查询半径 1.5 格的候选。排除自己和非敌对目标，检查竖直受击区间、水平距离、朝向点积不小于 cos(45°) 以及墙体遮挡。目标中心水平重合时单独处理，避免归一化零向量。对同一次标记和同一目标最多结算一次，基础伤害 10。桥上和桥下必须按高度与实体板过滤，仅比较 XZ 会误伤。伤害、阵营和生命值属于游戏层。

**技能。** 示例在施法者脚底上方 0.8 格生成半径 0.12 的 ember，水平速度 6 格/秒，寿命 90 步，基础伤害 20。步末创建，下一步才移动。游戏层用相邻位置的连续扫掠检查障碍和可受击对象，忽略发射者，最早命中时结算并销毁。投射物不使用贴地角色的 Support 吸附逻辑。[战斗示例](examples/combat.mjs)进一步演示伤害与状态结算。

**取消与恢复。** 场景切换或实体销毁时清理挂点、拖尾、未消费事件和方向缓存。重新加载动画资源时让正在播放的动作保留旧版租约到完成，循环状态在循环边界切换。若支持中途存档，保存下一待处理 age、状态名、朝向、cycle、play_id、剩余冷却和已提交玩法结果。读档不可重新发送之前的命中事件。

## 6. QuickJS 示例与验收

[完整脚本](examples/hero-animation.mjs) 使用 ecs.start 的 config.actor 创建一个独立角色。如果用 [场景管理](scene.md) 的 hero，去掉 start 内的创建步骤，把相同组件和 game.Feedback 放到玩家 Prefab。场景不能同时加载两个控制同一角色的脚本。

- hero.control 读取动作边沿和相机轴，写入 MoveIntent、AnimationIntent。脚本不写 Animator.age 或 Sprite.frame。
- hero.feedback 在下一步消费 events 中的 Animation 项，分别累计脚步、挥剑和施法。模拟反馈与战斗结算分开，防止重复伤害。
- 未挂 Animator 的精灵仍允许现有脚本直接控制 Sprite.frame。挂载后该字段只充当初始或缺帧回退，拒绝脚本逐帧覆盖。

在仓库根目录运行 `node docs/examples/check-animation.mjs`。验证宿主读取真实示例 JSON 和脚本，用单角色内存模型推进固定步。覆盖八方向与迟滞、撞墙停步、两轮行走四次脚步、攻击期间反向输入、命中时刻、技能优先级、施法次数和冷却恢复。它不验证真实 QuickJS 绑定、PNG 内容、物理扫掠、伤害与 wgpu 绘制。

后续集成测试需对比不同显示刷新率下的事件序列，检查切场后无旧事件、两个共享动画的实体独立播放、镜头旋转不改变命中方向，以及桥上挥剑不会命中桥下目标。
