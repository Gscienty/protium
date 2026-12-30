// 独立练习场。宿主注入 config 和由 config.animation 解析出的 animation。
export function register(ecs) {
  ecs.component("game.Score", { damage: "u32", kills: "u32", rejected: "u32" })
  ecs.start(({spawn, config, animation}) => {
    spawn({...animation.actor, ...config.hero, "game.Score": {damage:0, kills:0, rejected:0}})
    spawn(config.target)
  })
  ecs.system({
    name:"combat.input", phase:"beforeMotion",
    read:["Animator","Combatant","game.Score"], write:["MoveIntent","SkillIntent"]
  }, ({query,get,patch,input,camera}) => {
    for (const id of query("game.Score","Combatant","Animator","MoveIntent","SkillIntent")) {
      if (get(id,"Combatant").hp === 0) continue
      const x = input.x*camera.right.x + input.z*camera.forward.x
      const z = input.x*camera.right.z + input.z*camera.forward.z
      const scale = 3 / Math.max(1, Math.hypot(x,z))
      const locked = get(id,"Animator").lockMotion
      const skill = locked ? "none" : input.skillPressed ? "fireball" : input.attackPressed ? "slash" : "none"
      patch(id,"SkillIntent",{skill,x,z})
      patch(id,"MoveIntent",{x:locked ? 0 : x*scale,z:locked ? 0 : z*scale})
    }
  })
  ecs.system({
    name:"combat.feedback", phase:"beforeMotion", after:["combat.input"],
    write:["game.Score"]
  }, ({query,get,patch,events}) => {
    for (const id of query("game.Score")) {
      const score = {...get(id,"game.Score")}
      for (const e of events) {
        if (e.type !== "Combat" || e.source !== id) continue
        if (e.kind === "DamageApplied") score.damage += e.hpLost
        if (e.kind === "Died") score.kills++
        if (e.kind === "CastRejected") score.rejected++
      }
      patch(id,"game.Score",score)
    }
  })
}
