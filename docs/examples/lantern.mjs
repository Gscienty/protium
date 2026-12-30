// QuickJS 场景入口。宿主传入 ECS SDK，所有游戏进度保存在组件中。
export function register(ecs) {
  ecs.component("game.Player", { score: "u32", won: "bool" })
  ecs.component("game.Firefly", { radius: "f32" })
  ecs.component("game.Glow", { ticks: "u32" })

  ecs.start(({ spawn }) => {
    spawn({
      Transform: { x: 0, y: 0, z: 0 },
      Body: { radius: 0.25, height: 1.5 },
      MoveIntent: { x: 0, z: 0 },
      Sprite: { atlas: "hero", frame: "idle" },
      "game.Player": { score: 0, won: false }
    })
    for (const x of [1, 2, 3]) {
      spawn({
        Transform: { x, y: 0, z: 0 },
        Sprite: { atlas: "effects", frame: "firefly" },
        "game.Firefly": { radius: 0.25 }
      })
    }
    spawn({
      Transform: { x: 4, y: 1, z: 0 },
      Light: { intensity: 0 }
    })
  })

  ecs.system({
    name: "collect", phase: "beforeMotion",
    read: ["Transform", "game.Firefly"], write: ["game.Player"],
    structural: ["despawn", "add:game.Glow"]
  }, ({ query, get, patch, add, despawn }) => {
    for (const hero of query("game.Player", "Transform")) {
      const player = get(hero, "game.Player")
      if (player.won) continue
      const p = get(hero, "Transform")
      let score = player.score
      for (const id of query("game.Firefly", "Transform")) {
        const f = get(id, "Transform")
        if (Math.hypot(p.x - f.x, p.z - f.z) > get(id, "game.Firefly").radius) continue
        despawn(id)
        score++
      }
      if (score === player.score) continue
      const won = score >= 3
      patch(hero, "game.Player", { score, won })
      if (won) add(hero, "game.Glow", { ticks: 60 })
    }
  })

  ecs.system({
    name: "move", phase: "beforeMotion", after: ["collect"],
    read: ["game.Player"], write: ["MoveIntent", "Sprite"]
  }, ({ input, query, get, patch }) => {
    for (const id of query("game.Player", "MoveIntent", "Sprite")) {
      const { won } = get(id, "game.Player")
      const speed = won ? 0 : 3 / Math.max(1, Math.hypot(input.x, input.z))
      const x = input.x * speed, z = input.z * speed
      patch(id, "MoveIntent", { x, z })
      patch(id, "Sprite", { frame: won ? "cheer" : (x || z) ? "walk" : "idle" })
    }
  })

  ecs.system({
    name: "light", phase: "beforeMotion", after: ["collect"],
    read: ["game.Player"], write: ["Light"]
  }, ({ query, get, patch }) => {
    const won = query("game.Player").some(id => get(id, "game.Player").won)
    for (const id of query("Light")) patch(id, "Light", { intensity: won ? 2 : 0 })
  })

  ecs.system({
    name: "glow", phase: "beforeMotion", after: ["move"],
    write: ["game.Glow", "Sprite"], structural: ["remove:game.Glow"]
  }, ({ query, get, patch, remove }) => {
    for (const id of query("game.Glow", "Sprite")) {
      const ticks = get(id, "game.Glow").ticks - 1
      if (ticks === 0) remove(id, "game.Glow")
      else patch(id, "game.Glow", { ticks })
      patch(id, "Sprite", { frame: ticks % 10 < 5 ? "cheer" : "shine" })
    }
  })
}
