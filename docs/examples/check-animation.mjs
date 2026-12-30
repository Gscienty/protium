// Node 验证宿主，仅模拟一个实体、水平地面及固定步调度。
import assert from "node:assert/strict"
import { readFileSync } from "node:fs"
import { register } from "./hero-animation.mjs"
const config = JSON.parse(readFileSync(new URL("./hero-animation.json", import.meta.url)))
const { atlas, clips, machine: m } = config
const duration = c => c.ticks.reduce((a,b)=>a+b,0)
assert.equal(atlas.rows.length, 8)
assert.equal(new Set(atlas.rows).size, 8)
assert.equal(atlas.rows.length * atlas.cell[1], atlas.imageSize[1])
for (const c of Object.values(clips)) {
  assert(c.ticks.every(t => Number.isInteger(t) && t > 0))
  assert((c.column + c.ticks.length)*atlas.cell[0] <= atlas.imageSize[0])
  for (const e of c.events) assert(e.at >= 0 && e.at < duration(c))
}
for (const s of Object.values(m.states)) assert(clips[s.clip])
for (const t of m.transitions) assert([...t.from,t.to].every(s => m.states[s]))
let row, pending=[], tick=0, readyAt=0, age=0, state=m.initial, direction=config.directions.initialXZ
const systems=[], log=[]
register({
  component(){},
  start(fn){fn({config,spawn(data){row=structuredClone(data)}})},
  system(meta,fn){assert((meta.after??[]).every(n=>systems.some(s=>s.name===n)));systems.push({...meta,fn})}
})
const camera={right:{x:1,z:0},forward:{x:0,z:-1}}
function sector([x,z],prev) {
  const angle = Math.atan2(-x,z)*180/Math.PI
  if(prev!=null && Math.abs((angle-prev*45+540)%360-180)<=22.5+config.directions.hysteresisDeg) return prev
  return (Math.floor(angle/45+0.5)+8)%8
}
function step(input={}, blocked=false) {
  const now=tick++, stateDef=m.states[state]
  row.Animator={state,lockMotion:stateDef.lockMotion,skillReady:now>=readyAt}
  for (const s of systems) s.fn({
    input:{x:0,z:0,...input},camera,events:pending,
    query:(...keys)=>keys.every(k=>k in row)?["hero"]:[],
    get:(_,k)=>{assert([...s.read??[],...s.write].includes(k));return {...row[k]}},
    patch:(_,k,v)=>{assert(s.write.includes(k));Object.assign(row[k],v)}
  })
  pending=[]
  const a=row.AnimationIntent
  const transition=condition=>{
    const t=m.transitions.filter(t=>t.from.includes(state)&&t.when===condition).sort((a,b)=>b.priority-a.priority)[0]
    if(!t)return false
    state=t.to;age=0
    if(state==="Skill")readyAt=now+m.skillCooldownTicks
    return true
  }
  if(!stateDef.lockMotion && (a.faceX||a.faceZ)) direction=[a.faceX,a.faceZ]
  if(a.action!=="skill" || now>=readyAt) transition(a.action)
  const speed=blocked||m.states[state].lockMotion?0:Math.hypot(row.MoveIntent.x,row.MoveIntent.z)
  if(speed>=m.startSpeed)transition("moving")
  else if(speed<=m.stopSpeed)transition("stopped")
  const clip=clips[m.states[state].clip]
  for(const e of clip.events.filter(e=>e.at===age)) {
    const event={...e,type:"Animation",actor:"hero",tick:now}
    pending.push(event);log.push(event)
  }
  let i=0, end=clip.ticks[0]
  while(age>=end)end+=clip.ticks[++i]
  const sample=[state,age,atlas.rows[sector(direction)],i]
  if(++age===duration(clip)) {
    if(clip.loop)age=0
    else assert(transition("finished"))
  }
  return sample
}
for(const [i,d] of [[0,[0,1]],[1,[-1,1]],[2,[-1,0]],[3,[-1,-1]],[4,[0,-1]],[5,[1,-1]],[6,[1,0]],[7,[1,1]]])assert.equal(sector(d),i)
assert.equal(sector([-0.45,1],0),0)
assert.equal(sector([-0.6,1],0),1)
assert.equal(step({x:1},true)[0],"Idle")
for(let i=0;i<72;i++) assert.equal(step({x:1})[0],"Walk")
const attack=tick
assert.deepEqual(step({x:1,attackPressed:true}),["Attack",0,"E",0])
for(let i=1;i<24;i++)assert.deepEqual(step({x:-1,skillPressed:true}).slice(0,3),["Attack",i,"E"])
assert.deepEqual(log.filter(e=>e.kind==="Melee").map(e=>e.tick),[attack+8])
const skill=tick
assert.deepEqual(step({z:1,skillPressed:true,attackPressed:true}),["Skill",0,"N",0])
for(let i=1;i<36;i++)step()
assert.equal(step({skillPressed:true})[0],"Idle")
assert.deepEqual(log.filter(e=>e.kind==="Cast").map(e=>e.tick),[skill+18])
assert.deepEqual(row["game.Feedback"],{steps:4,swings:1,casts:1})
while(tick<skill+m.skillCooldownTicks)step()
assert.equal(step({skillPressed:true})[0],"Skill")
console.log("PASS: eight directions, blocked walk, events, lock, cooldown",row["game.Feedback"])
