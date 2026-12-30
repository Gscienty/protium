# 功能模块与源码依赖

[返回架构总览](README.md) · [接口与集成测试](integration.md)

每行对应一个拟建的 `src/<路径>.rs`。例如 `sim/move_body` 对应 `src/sim/move_body.rs`。父模块只声明子模块及重导出。表内短名取路径末段，唯一。**A 的依赖栏列出 B，表示 A 可以引用 B 的类型或调用 B，B 无须知道 A。** 只列直接内部依赖，标准库和外部库另列。表按依赖优先排序。单 crate 中这是设计约束，Rust 不会自动禁止反向导入。

## 核心、平台协议与资源

[资源管理设计](assets.md)规定资源格式、请求合并、租约和 GPU 准备协议。

| 文件 | 直接依赖 | 持有状态、提供的操作和产物 |
|---|---|---|
| core/id | - | 定义 Entity、SceneId、AssetKey、AssetVersion、RequestId，运行时键含槽号与代数，互不隐式转换 |
| core/space | - | 定义 Pose、Aabb、Ray、Viewport，统一世界轴、矩阵和画布换算 |
| core/clock | - | FixedClock 保存余量，advance 返回步数、插值系数和丢弃步数 |
| ports/events | id, space | 定义 HostEvent、FetchRequest、FetchResult、SoundCmd，跨平台边界只传值和共享字节 |
| input/actions | events | 保存物理键、动作映射和边沿队列，route 处理焦点，take_tick 生成 Actions |
| combat/types | id, space | 定义技能、伤害、状态表，战斗组件、命中键和事件，不引用 ECS 存储 |
| assets/format | id, space, types | 定义 Manifest、SceneDef、PrefabDef、ChunkDef、TileSet、MapDef、SurfaceDef、AtlasDef、Animation、AnimationClip、MeshData、Material、ShaderSource、ParticleEffect、ImageData 和音频字节及脚本源文本格式 |
| assets/decode | format | 按资源种类解析 JSON、PNG、网格，检查索引、像素范围与长度，返回 Payload 或 DecodeError |
| assets/store | id, format | 独占路径索引、版本、引用计数与 Payload，定义 Store、Requirement、ReadySet 和 PrepareReport，提供 retain、get、publish、release |
| assets/load | id, events, format, decode, store | 管理在途表与依赖遍历，去重请求、检测清单环、校验响应编号，输出待下载列表和就绪集合 |
| web/dom | events, space | 持有监听器和帧回调，归一化指针、尺寸、焦点与时间，销毁时注销 |
| web/fetch | events | 执行请求，将成功字节或 HTTP 错误连同请求号投递到邮箱 |
| web/sound | events, id | 管理音频上下文、解码缓存和播放节点，执行准备、播放、停止和释放命令 |

## 场景与模拟

| 文件 | 直接依赖 | 持有状态、提供的操作和产物 |
|---|---|---|
| sim/visual | id, space | 定义 MeshInstance、Sprite、Camera、Light、阴影、粒子发射器、环境和体积组件，详见[对象目录](script-render.md) |
| sim/components | id, space, visual | 定义 Transform、Body、Collider、MoveIntent、Support、Animator、AnimationIntent、AnimationPose、ScriptBinding、Trigger、Portal 和 Parent |
| sim/world | id, components, types | 独占实体代数表及各组件列，spawn、despawn、按实体查询、分列借用，清理失效引用 |
| sim/commands | id, components, world | 缓存结构变更，flush 按提交顺序校验并应用，系统遍历中禁止增删列 |
| sim/transform | world, components, space | 保存上一固定步位姿，按父先子后传播世界变换，拒绝父子环 |
| sim/terrain | id, space, format | 从地图建立 XZ 网格索引，提供地形面、边界链接、高度与射线查询 |
| sim/spatial | id, components, space | 维护静态与动态碰撞代理、传感器和 XZ 网格，提供去重候选 |
| sim/collision | id, components, space, spatial | 计算形状重叠、扫掠区间、最早接触、分离和滑动 |
| sim/support | id, components, terrain, spatial, collision, space | 选择支撑面、判断坡度与台阶、检查净空和接缝 |
| sim/move_body | world, components, terrain, spatial, collision, support, space, id | 读取移动意图，求解滑动和坡面高度，写 Body、Support 与根变换，返回碰撞记录 |
| sim/triggers | id, world, components, terrain, spatial, collision, move_body | 按重叠集合与实际移动轨迹，输出 Enter、Exit，切场时清空集合 |
| scene/prefab | id, format, store, components, space | 递归展开模板，合并实例覆盖，生成稳定路径和待解析引用 |
| scene/tilemap | id, format, store, space | 解析分层格子，生成分块网格、支撑面和边界连接信息 |
| scene/build | id, format, store, world, components, terrain, transform, prefab, tilemap, spatial, support | 校验跨文件引用，在临时 World 创建实体、地形索引和出生点，返回 SceneInstance |
| scene/stream | id, space, format, load, store, build | 计算分块窗口，控制块请求代数、激活、冷却、迁移与卸载 |
| scene/switch | id, load, store, build | 持有当前和候选实例、切换序号及资源租约，prepare、commit、cancel 管理切换 |
| sim/anim_events | id, space, format | 定义动画事件和去重键，按时间标记收集并分发事件 |
| sim/animator | world, components, format, store, anim_events, id, space | 动作转移、移动锁定、实际速度判定、推进片段并写入 AnimationPose |
| combat/skill | types, world, components, store, format | 预检技能、生成动作请求、确认起手、支付费用、维护冷却 |
| combat/hit | types, world, components, spatial, collision, terrain, space | 受击代理、近战范围和视线检测、按目标去重 |
| combat/projectile | types, world, components, spatial, collision, terrain, hit, commands | 连续扫掠、穿透计数、弹体生成和销毁 |
| combat/buff | types, world, components | 状态叠加、属性重算、移除和周期伤害申请 |
| combat/damage | types, world | 伤害减免、护盾、扣血和死亡结果 |
| combat/resolve | types, skill, hit, projectile, buff, damage, anim_events, animator, world, commands, store | 固定步编排、消费玩法标记、排序结算、生成战斗事件 |
| game/hooks | actions, world, commands, triggers, move_body, anim_events, types, id | 定义含候选场景准备、提交与取消钩子的 Game、GameAccess、StepEvents 与游戏输出，供外部游戏实现，禁止直接切换场景实例 |
| script/protocol | id, space | 定义组件 schema、系统描述符、TickInput、ScriptCommand、ScriptHost 和脚本错误，使用逻辑键与值 |
| script/game | protocol, hooks, actions, world, components, commands, triggers, move_body, store, visual | ScriptGame 实现 Game，准备候选上下文、验证系统依赖并排序、投影订阅字段、验证命令、缓存上步事件 |
| web/quickjs | protocol | 实现 ScriptHost，桥接独立 QuickJS WASM，管理执行预算和上下文释放 |

## 表现、交互和渲染输入

| 文件 | 直接依赖 | 持有状态、提供的操作和产物 |
|---|---|---|
| view/animation | id, space, components, format, store | 读取 AnimationPose，按相机方向与迟滞选择图集行，解析 UV 和锚点 |
| view/camera | space | 跟随插值目标，输出 CameraView、水平基向量、视锥和屏幕拾取射线 |
| view/fx | id, space, visual, format, store | 固定步更新粒子池，消费发射请求，提供活粒子供提取 |
| ui/layout | actions, id, space | 保存焦点和控件树，命中测试、排版、生成 UiAction 和带裁剪矩形的字形及图片列表 |
| audio/mixer | id, events, space | 按事件编号去重，计算距离衰减与分组音量，输出 SoundCmd |
| render/frame | id, space | 纯数据 RenderFrame、SpriteInstance、MeshInstanceData、ParticleInstance、ShadowView、LightData、UiQuad 和资源版本引用 |
| render/extract | visual, frame, world, components, animation, camera, fx, layout, store, space | 视锥剔除、插值、方向选帧，将 UI 和世界数据复制到可复用快照 |
| render/batch | frame, id | 生成实例范围和 DrawBatch，区分不透明、镂空与混合，保持透明顺序 |
| debug/stats | - | 聚合耗时、上传字节、批次数与丢步数，生成统计快照 |

## GPU 执行与装配

[渲染器详细设计](renderer.md)规定了各模块之间的数据格式和阶段顺序。

| 文件 | 直接依赖 | 持有状态、提供的操作和产物 |
|---|---|---|
| gpu/context | - | 异步创建并持有 Surface、Device、Queue 和表面配置，统一获取帧和恢复错误 |
| gpu/targets | context, space | 按尺寸和格式创建世界颜色、深度、后处理临时纹理及可选阴影图 |
| gpu/cache | context, id, store, format | 维护资源版本到纹理、网格缓冲及材质绑定的映射，按预算上传并报告驻留集合 |
| gpu/pipelines | context, targets, store, format | 管理 WGSL、绑定布局和渲染管线，键包含目标格式、混合、深度模式与采样数 |
| gpu/upload | context, frame, batch | 管理逐帧相机、灯光及实例缓冲容量，将批次打包为 GPU 布局并写入队列 |
| passes/shadow | pipelines, cache, upload, batch, targets | 从主光源视角写阴影深度，关闭时绑定默认纹理 |
| passes/opaque | pipelines, cache, upload, batch, targets | 清空主颜色与深度，绘制地形、建筑及镂空精灵 |
| passes/blend | pipelines, cache, upload, batch, targets | 加载主颜色与深度，绘制半透明物体，关闭深度写入 |
| passes/post | pipelines, targets | 读取颜色和深度，执行可选效果和最终放大，写入表面颜色 |
| passes/overlay | pipelines, cache, upload, batch | 加载表面颜色，按裁剪区绘制 UI，禁用世界深度 |
| gpu/renderer | context, targets, cache, pipelines, upload, batch, frame, store, shadow, opaque, blend, post, overlay, stats | 统一 prepare 和 draw，持有上述 GPU 状态，分配编码器、调度阶段、提交和呈现 |
| app/runtime | clock, events, actions, load, store, switch, stream, build, hooks, commands, transform, move_body, triggers, animator, anim_events, resolve, animation, camera, fx, layout, mixer, extract, frame, stats | 持有 CPU 子系统与游戏实例，消费邮箱，运行固定步，输出帧、资源需求及平台命令 |
| web/start | dom, fetch, sound, runtime, renderer, context, events, hooks, game, quickjs | 唯一装配点，创建运行时和渲染器，连接浏览器回调、上传反馈及退出清理 |

## 外部依赖的归属

- `wasm-bindgen`、`wasm-bindgen-futures`、`web-sys` 限于 Web 适配与 Canvas 创建表面的边界。建议将库产物配置为 cdylib 和 rlib，保留原生逻辑测试入口。
- `wgpu` 限于 gpu 和 passes，`bytemuck` 用于显式 GPU 上传布局。禁止直接把 Rust 组件内存当作 WGSL 结构传输。
- `glam` 提供向量和矩阵，`serde`、`serde_json` 解析清单与地图，`png` 解码图集。首版网格使用带索引的 JSON 数据，文字使用预制字形图集与度量表。
- 以上均为候选依赖。先在最小画面阶段验证目标平台和版本组合，再锁定依赖。首版不引入通用 ECS、物理引擎或动态渲染图。

## 核对方法

在仓库根目录运行 `python3 docs/check_modules.py`。检查器读取以上表格，检查短名唯一、引用完整和依赖优先顺序。只要每条边都指向更早的行，就不会存在环。它检查设计表，无法证明未来 Rust 源码遵守边界。
