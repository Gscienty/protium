// 双实体固定步参考模型。投射物仅模拟水平直线与静止目标。
import assert from "node:assert/strict"
import {readFileSync} from "node:fs"
import {register} from "./combat.mjs"
const load = file => JSON.parse(readFileSync(new URL(file,import.meta.url)))
const c=load("./combat.json"), a=load(c.animation)
assert.equal(c.tickRate,a.tickRate)
const rows=[], systems=[], history=[]
register({
  component(){},
  start(fn){fn({spawn:r=>rows.push(structuredClone(r)),config:c,animation:a})},
  system(s,fn){assert((s.after??[]).every(n=>systems.some(t=>t.name===n))); systems.push({...s,fn})}
})
const [hero,target]=rows, h=hero.Combatant, t=target.Combatant
const ready={}, seen=new Set()
let now=0, pending=[], cast=null, shot=null, burn=null
function emit(kind,fields={}) {
  const e={type:"Combat",kind,source:0,target:1,tick:now,...fields}
  pending.push(e); history.push(e)
}
function amount(d,def) {
  const raw=d.base+Math.floor(h.power*d.powerBp/10000)
  return d.element==="physical"?Math.max(0,raw-def.armor):Math.floor(raw*(10000-def.fireResistBp)/10000)
}
function hit(key,id) {
  if(seen.has(key)||!t.hp)return
  seen.add(key)
  const d=c.damage[id], n=amount(d,t), absorbed=Math.min(t.shield,n)
  t.shield-=absorbed
  const hpLost=Math.min(t.hp,n-absorbed)
  t.hp-=hpLost
  emit("DamageApplied",{hpLost,absorbed})
  if(!t.hp){burn=null; emit("Died");return}
  if(hpLost && d.onHit) {
    const b=c.buffs[d.onHit]
    burn={...b,end:now+b.duration,next:burn?.next??now+b.period}
    emit("BuffApplied")
  }
}
function melee(box,pos,team,dir,wall=false) {
  const p=hero.Transform, dx=pos.x-p.x,dz=pos.z-p.z,r=target.HurtBox.radius
  const bottom=pos.y+target.HurtBox.offsetY
  if(!c.teams[h.team].includes(team)||bottom>=p.y+box.maxY||bottom+target.HurtBox.height<=p.y+box.minY)return false
  const along=dx*dir.x+dz*dir.z, side=Math.abs(dx*dir.z-dz*dir.x)
  const theta=box.halfAngleDeg*Math.PI/180
  const s=Math.min(box.range,Math.max(0,along*Math.cos(theta)+side*Math.sin(theta)))
  const dist=side<=along*Math.tan(theta)?Math.max(0,Math.hypot(dx,dz)-box.range):
    Math.hypot(along-s*Math.cos(theta),side-s*Math.sin(theta))
  return dist<=r && !(box.lineOfSight&&wall)
}
function step(input={}) {
  const events=pending; pending=[]
  hero.Animator.lockMotion=!!cast
  for(const s of systems)s.fn({
    events,input:{x:0,z:0,...input},camera:{right:{x:1,z:0},forward:{x:0,z:-1}},
    query:(...keys)=>rows.flatMap((r,i)=>keys.every(k=>k in r)?[i]:[]),
    get:(i,k)=>{assert([...(s.read??[]),...s.write].includes(k));return {...rows[i][k]}},
    patch:(i,k,v)=>{assert(s.write.includes(k));Object.assign(rows[i][k],v)}
  })
  const req=hero.SkillIntent, skill=c.skills[req.skill]
  if(skill) {
    if(now<(ready[req.skill]??0)||h.mana<skill.mana)emit("CastRejected")
    else {
      const clip=a.clips[a.machine.states[skill.state].clip]
      assert.equal(clip.events.filter(e=>e.kind===skill.marker).length,1)
      const length=Math.hypot(req.x,req.z)
      assert(length>0,"fixture aims east")
      cast={skill,clip,start:now,dir:{x:req.x/length,z:req.z/length}}
      h.mana-=skill.mana;ready[req.skill]=now+skill.cooldown
    }
  }
  if(burn && now>=burn.end)burn=null
  if(burn && now===burn.next){burn.next+=burn.period;hit("burn:"+now,burn.damage)}
  if(shot) {
    const p=shot, old=p.x
    p.x+=p.speed/c.tickRate
    const edge=target.Transform.x-target.HurtBox.radius-p.radius
    if(old<=edge && p.x>=edge){hit("shot:"+p.start,p.damage);shot=null}
    else if(now-p.start>=p.lifetime)shot=null
  }
  if(cast) {
    const {skill:s,clip,start,dir}=cast,age=now-start
    if(clip.events.some(e=>e.kind===s.marker&&e.at===age)){
      if(s.hitBox && melee(c.hitBoxes[s.hitBox],target.Transform,t.team,dir)){
        hit("blade:"+start,s.damage);hit("blade:"+start,s.damage)
      }
      if(s.projectile){assert.equal(dir.x,1);shot={...c.projectiles[s.projectile],x:hero.Transform.x,start:now};emit("Spawned")}
    }
    if(age+1===clip.ticks.reduce((x,y)=>x+y))cast=null
  }
  now++
}
const blade=c.hitBoxes.blade,east={x:1,z:0}
assert(!melee(blade,{...target.Transform,y:2},t.team,east))
assert(!melee(blade,target.Transform,h.team,east))
assert(!melee(blade,target.Transform,t.team,east,true))
assert(!melee(blade,target.Transform,t.team,{x:-1,z:0}))
assert.equal(amount(c.damage.flame,{fireResistBp:2500}),15)
for(let i=0;i<=142;i++)step({x:i===0||i===24||i===60?1:0,attackPressed:i===0,skillPressed:i===24||i===60})
assert.deepEqual(history.filter(e=>e.kind==="DamageApplied").map(e=>[e.tick,e.hpLost]),[[8,8],[50,20],[80,4],[110,4],[140,4]])
assert.equal(history.find(e=>e.kind==="Spawned").tick,42)
assert.equal(h.mana,8)
assert.equal(t.hp,0)
assert.deepEqual(hero["game.Score"],{damage:40,kills:1,rejected:1})
console.log("PASS",hero["game.Score"])
