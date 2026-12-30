// 独立示例场景。宿主把配置中的 actor 作为只读启动参数传入。
export function register(ecs) {
  ecs.component("game.Feedback", { swings: "u32", casts: "u32", steps: "u32" })
  ecs.start(({ spawn, config }) => {
    spawn({ ...config.actor, "game.Feedback": { swings: 0, casts: 0, steps: 0 } })
  })

  ecs.system({
    name: "hero.control", phase: "beforeMotion",
    read: ["Animator", "game.Feedback"], write: ["AnimationIntent", "MoveIntent"]
  }, ({ query, get, patch, input, camera }) => {
    const { right, forward } = camera
    const x = input.x * right.x + input.z * forward.x
    const z = input.x * right.z + input.z * forward.z
    const length = Math.hypot(x, z)
    for (const id of query("game.Feedback", "Animator", "AnimationIntent", "MoveIntent")) {
      const a = get(id, "Animator")
      const skill = input.skillPressed && a.skillReady
      const action = a.lockMotion ? "none" : skill ? "skill" : input.attackPressed ? "attack" : "none"
      const speed = a.lockMotion || action !== "none" ? 0 : 3 / Math.max(1, length)
      patch(id, "MoveIntent", { x: x * speed, z: z * speed })
      patch(id, "AnimationIntent", {
        action, faceX: length ? x / length : 0, faceZ: length ? z / length : 0
      })
    }
  })

  ecs.system({
    name: "hero.feedback", phase: "beforeMotion", after: ["hero.control"],
    write: ["game.Feedback"]
  }, ({ query, get, patch, events }) => {
    for (const id of query("game.Feedback")) {
      const counts = { ...get(id, "game.Feedback") }
      for (const e of events) {
        if (e.type !== "Animation" || e.actor !== id) continue
        if (e.kind === "Swing") counts.swings++
        if (e.kind === "Cast") counts.casts++
        if (e.kind === "Footstep") counts.steps++
      }
      patch(id, "game.Feedback", counts)
    }
  })
}
