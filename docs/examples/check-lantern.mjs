// 仅验证示例逻辑。用内存对象代替 Rust World 和 QuickJS 桥。
import assert from "node:assert/strict"
import { register } from "./lantern.mjs"
const rows = new Map(), systems = [], types = new Set()
let start, next = 0
register({
  component(name) { assert(!types.has(name)); types.add(name) },
  start(fn) { start = fn },
  system(meta, fn) { systems.push({ ...meta, fn }) }
})
start({ spawn(data) { rows.set("1:" + next++ + ":1", data) } })
const order = []
while (order.length < systems.length) {
  const ready = systems.find(s => !order.includes(s) &&
    (s.after ?? []).every(name => order.some(t => t.name === name)))
  assert(ready, "系统依赖缺失或成环")
  order.push(ready)
}
function tick(x) {
  const deferred = []
  for (const s of order) {
    const canRead = key => assert([...s.read ?? [], ...s.write ?? []].includes(key))
    const queue = (op, fn) => { assert(s.structural.includes(op)); deferred.push(fn) }
    s.fn({
      input: { x, z: 0 },
      query(...keys) {
        keys.forEach(canRead)
        return [...rows.keys()].filter(id => keys.every(k => k in rows.get(id)))
      },
      get(id, k) { canRead(k); return { ...rows.get(id)[k] } },
      patch(id, k, data) {
        assert(s.write.includes(k))
        Object.assign(rows.get(id)[k], data)
      },
      despawn(id) { queue("despawn", () => assert(rows.delete(id))) },
      add(id, k, v) { queue("add:" + k, () => { rows.get(id)[k] = v }) },
      remove(id, k) { queue("remove:" + k, () => { delete rows.get(id)[k] }) }
    })
  }
  for (const row of rows.values()) {
    if (row.MoveIntent) row.Transform.x += row.MoveIntent.x / 60
  }
  deferred.forEach(fn => fn())
}
const [hero, , , , lamp] = rows.values()
assert.equal(rows.size, 5)
tick(0)
assert.equal(hero.Sprite.frame, "idle")
for (let i = 0; i < 65 && !hero["game.Player"].won; i++) tick(1)
assert.deepEqual(hero["game.Player"], { score: 3, won: true })
assert.equal(rows.size, 2)
assert.equal(lamp.Light.intensity, 2)
assert.equal(hero.MoveIntent.x, 0)
assert.equal(hero["game.Glow"].ticks, 60)
for (let i = 0; i < 60; i++) tick(1)
assert(!("game.Glow" in hero))
assert.equal(hero.Sprite.frame, "cheer")
console.log("PASS", order.map(s => s.name), hero["game.Player"])
