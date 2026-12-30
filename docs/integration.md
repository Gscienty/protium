# 从源码依赖到运行时调用

[总览](README.md) · [63 个模块的直接依赖](modules.md)

脚本模式下 G 为 ScriptGame，内部持有 ScriptHost。runtime 在构建候选实体前调用 Game 注册组件和系统，构建后执行 start，成功后才可提交。详见 [ECS 调度](ecs.md)。取消和提交时同步处理脚本上下文。原生 Game 可使用空钩子。详见[脚本调度和渲染对象目录](script-render.md)。

## 1. 谁拥有状态

```text
web/start
├── 邮箱、DOM 监听器、下载任务、音频节点
├── Runtime<G>
│   ├── 时钟、动作队列、游戏 G、命令缓冲、统计
│   ├── Loader、Store、SceneSwitch
│   │   ├── active  → SceneInstance { World, Terrain, SpatialIndex, 路径表, 分块, 租约 }
│   │   └── pending → 切换编号、租约、必要资源、可选的候选实例
│   └── 相机、触发记录、粒子、UI、混音器、RenderFrame
└── Renderer
    ├── Context、Targets、Cache、Pipelines、Upload
    └── 批次临时区和统计
```

只有装配点同时持有 Runtime 与 Renderer。Runtime 不调用 Renderer，Renderer 不查询 World。浏览器回调只向邮箱写入结果，不在 await 期间持有引擎借用。下面是调用协议草图，类型名表示数据归属，省略错误分支。

```rust
// web/start 的一次帧回调
let requests = runtime.ingest(now, mailbox.drain());
fetch.dispatch(requests);
let preparation = renderer.prepare(runtime.store(), runtime.required(), byte_budget);
runtime.advance(preparation);             // 提交候选场景、模拟、生成快照
sound.dispatch(runtime.take_audio());
let report = renderer.draw(runtime.frame(), runtime.store());
runtime.finish(report.stats);       // 释放本帧已用完的租约
```

prepare 和 draw 分离有两个原因。候选场景尚未进入快照也需要上传资源。没有可呈现的表面时，下载和准备仍可推进。[PrepareReport](assets.md) 区分已就绪、等待中和失败的资源版本与管线变体，stats 使用共享统计类型，二者均不含 GPU 对象。装配点负责把设备错误转成平台事件。设备重建后清空驻留集合，优先恢复当前场景。

## 2. 从地图到第一帧

下方为手工地形面的简化示例。完整的 Scene、Prefab 和分块 TileMap 见[场景管理设计](scene.md)及[村庄与旅馆配置](examples/scenes.json)。

最小输入约定如下。示例省略清单中网格与图集的文件内容，坐标单位为格，矩形顺序为 x、z、宽、深。

```json
{
  "spawn": [1, 0, 2],
  "surfaces": [
    {"id": "road", "rect": [0, 0, 8, 4], "y": 0, "links": ["side"]},
    {"id": "side", "rect": [0, 4, 2, 4], "y": 0, "links": ["road", "approach"]},
    {"id": "approach", "rect": [0, 8, 5, 2], "y": 0, "links": ["side", "ramp"]},
    {"id": "ramp", "rect": [3, 4, 2, 4], "y": 2, "riseZ": -2, "links": ["approach", "bridge"]},
    {"id": "bridge", "rect": [3, 0, 2, 4], "y": 2, "thickness": 0.2, "links": ["ramp"]}
  ],
  "meshes": [{"asset": "town", "materials": ["stone"], "at": [0, 0, 0]}],
  "actors": [{"id": "hero", "atlas": "hero_walk", "at": [1, 0, 2]}]
}
```

清单条目含逻辑名、类型、URL 和从引用角色到逻辑名的映射。例如 town_map 引用 town、stone 与 hero_walk，hero_walk 再引用 hero_png 和 lit。图集中的每帧记录像素矩形、脚底偏移、方向和持续毫秒数。场景文件只保存逻辑名，build 将其解析为运行时键。坡面高度为 y + riseX × 局部 X / 宽 + riseZ × 局部 Z / 深，缺省升高为 0。链接只允许在相接边界且高度差不超过步高时切换。

| 阶段 | 调用方 → 接收方 | 成功结果 | 失败和取消 |
|---|---|---|---|
| 请求 | runtime → switch.prepare → load | 为本次切换分配序号，保留依赖闭包，返回缺失项的下载请求 | 清单缺项或环直接拒绝，释放本次租约 |
| 下载 | start → fetch → 邮箱 → load | 按 RequestId 对应到资源键，decode 后由 store.publish 发布新版本 | 已失效请求不能覆盖新版本，共享请求仍有使用者时继续 |
| 构建 | switch → build | 校验出生点、支撑面链接、父子关系、图集帧范围，构造独立候选实例 | 构建失败丢弃候选，旧场景继续运行 |
| 驻留 | start → renderer.prepare → cache | 上传 active 与 pending 必要资源的并集，返回资源版本和管线变体的准备结果 | 超预算的纹理逐行分段上传，整张完成后才列入就绪集合 |
| 切换 | runtime → switch.commit | 固定步开始检查序号、构建结果和必要版本，全部匹配才替换 active | 无模拟步则等待。首次加载无 active 时仍推进时钟并显示加载界面 |
| 清理 | runtime.finish → store.release | 清空旧命令、接触及跟随目标，旧场景租约在最后一次使用后释放 | 缓存下一次 prepare 清理无引用版本，共享资源保留 |

场景相关命令携带 SceneId 和 Entity，防止两个 World 恰好使用相同实体槽号。切场提交时立即隔离旧命令和事件，延后释放的只有资源。若双场景必要资源总量超过配置上限，返回明确的容量错误并取消候选，避免无限等待。

## 3. 一次移动如何变成绘制实例

| 顺序 | 执行单元 | 读 | 写 |
|---|---|---|---|
| 每帧一次 | layout、actions | 指针、按键、上一帧控件矩形 | UI 命令、未消费动作队列 |
| 每步 1 | switch、stream、transform | 就绪集合、当前变换 | 当前场景、上一位姿 |
| 每步 1b | combat/buff（可选） | 当前步、状态集合 | 过期清理、控制标签、待结算脉冲 |
| 每步 2 | hooks.before_motion | Actions、角色状态、相机水平基向量 | 移动意图、授权组件字段、延迟命令 |
| 每步 2b | skill、animator 前置 | 动作意图、冷却 | 锁定动作方向、限制移动 |
| 每步 3 | move_body | 意图、根位姿、Terrain、SpatialIndex | 校正位置、当前支撑面、碰撞记录 |
| 每步 4 | transform、triggers | 校正后的父子位姿、上次重叠集合 | 世界变换、Enter 和 Exit |
| 每步 4b | animator 后置 | 实际速度、片段游标 | [动画姿态与事件](animation.md) |
| 每步 4c | combat/resolve（可选） | 标记、弹道、脉冲 | [伤害、状态与死亡事件](combat.md) |
| 每步 5 | hooks.after_motion、commands | 碰撞记录、触发与动画事件 | 游戏状态、实体增删、声音和 UI 请求 |
| 每步 6 | transform、fx | 变更后的层级、发射请求 | 最终世界变换、活粒子 |
| 每帧一次 | camera、layout、mixer | 插值目标、累计事件、游戏视图 | 镜头、UI 列表、声音命令 |
| 每帧一次 | extract、batch | 可见组件、镜头、图集、UI | RenderFrame 和分批的实例范围 |

每次系统调用结束就归还组件借用。before_motion 可写入意图、游戏状态和授权的表现字段，实体与组件增删推迟到步末。after_motion 对位置的修改排到下一步，避免触发记录与最终位置不符。新实体的前后位姿相同，下一步才进入碰撞检测。

**[桥下穿行测试](physics.md)。** 让角色沿 X 从 (1,0,2) 走到 (6,0,2)。进入 x=3 时保持 road，禁止按最高 Y 选择 bridge。另从坡道低端走到高端，再进入桥面，断言支撑面变为 bridge。两条路径在 x=4、z=2 的脚底高度应分别为 0 和 2。若模拟断言正确而画面错误，检查 extract 的脚底、相机矩阵和 opaque 的深度附件。

## 4. 画面阶段之间共享什么

完整的附件读写、管线布局和批次规则见[渲染器设计](renderer.md)。

| 阶段 | 输入与输出 | 必须满足的约束 |
|---|---|---|
| batch → upload | 快照 → 实例缓冲、批次起点和数量 | 不透明按管线、材质、网格分组。透明先按视空间距离降序，再合并相邻同材质项 |
| shadow → opaque | 阴影深度 → 场景光照 | 阴影关闭时走无阴影分支，主场景不可等待阴影资源 |
| opaque → blend | WorldColor、WorldDepth | 首版常规深度清为 1，比较 LessEqual。镂空先 discard，blend 加载原附件且只读深度 |
| blend → post | 世界颜色、深度 → 表面 | 后处理关闭也要执行最终拷贝或放大。不同分辨率走全屏采样，禁止同一纹理同时作为采样输入和颜色输出 |
| post → overlay | 表面颜色 → 表面颜色 | 保留上一阶段内容，使用画布实际像素尺寸，最后由 renderer 统一提交 |

## 5. 按可运行结果拆开发任务

以下步骤按前置关系实施。模块可以先提供最小子集，尚未启用的可选阶段不参与装配。

| 任务 | 前置 | 新增能力 | 可复现验收 |
|---|---|---|---|
| A 平台点亮 | 无 | web/start、dom、context、targets、最小 renderer，补 Cargo 产物与启动页 | WASM 页面清屏，缩为零再恢复，设备初始化失败显示原因 |
| B 遮挡样例 | A | frame、batch、upload、pipelines、cache、opaque、post，使用内存资源 | 固定相机下用方块遮住半个角色，互换提交顺序截图一致，镂空区透出背景 |
| C 纯模拟 | 无，可与 A 并行 | clock、actions、组件存储、terrain、move_body、transform、triggers | 原生单测覆盖两条桥路线、短按零步再多步、触发区只进入一次 |
| D 资源与地图 | C | format、decode、store、load、fetch、build、switch | 用假下载器逆序完成两次切场，只有最后一次生效。损坏图集保留旧场景 |
| E 可玩闭环 | B、D | runtime、hooks、commands、camera、animation、extract，接通实际上传 | 读取地图，键盘控制走桥，限制每帧上传量时不提前切场 |
| S 脚本接入 | A、C 验证桥接，E 后集成 | protocol、ScriptGame、QuickJS 宿主 | 用脚本控制角色，验证失效命令和超时处理。G 后验证桥灯与粒子联动 |
| F 对话与声音 | E | layout、overlay、mixer、sound | 进入触发区弹窗，确认不穿透，连续追赶三步仅播放一次 |
| G 视觉扩展 | E | fx、blend、shadow、景深、stats | 固定镜头逐项开关，对比颜色、深度、批次及帧耗时，关闭后仍可完成 E |

原生测试需显式指定宿主目标，因为仓库默认目标为 WASM。首个开发任务只需完成 A，首个 HD-2D 验收点是 B。
