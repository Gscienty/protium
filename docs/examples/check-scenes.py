"""Validate the bundled scene example and simulate a chunk walk."""
import json
from copy import deepcopy
from math import floor
from pathlib import Path

base = Path(__file__).parent
data = json.loads((base / "scenes.json").read_text())
catalog = json.loads((base / data["catalog"]).read_text())["assets"]

def expand(obj, prefix, offset, rows, stack=()):
    name = obj["prefab"]
    assert name not in stack, ("prefab cycle", stack, name)
    prefab = data["prefabs"][name]
    key = prefix + obj["id"]
    assert key not in rows, key
    components = deepcopy(prefab["components"])
    for kind, patch in obj.get("override", {}).items():
        assert patch.keys() <= components[kind].keys()
        components[kind].update(patch)
    pos = [x + y for x, y in zip(offset, obj["at"], strict=True)]
    rows[key] = (pos, components)
    for child in prefab.get("children", []):
        expand(child, key + "/", pos, rows, stack + (name,))

def locate(m, pos):
    gx, gz = (floor((pos[i] - m["origin"][i]) / m["tileSize"]) for i in (0, 2))
    cx, x = divmod(gx, m["chunkSize"])
    cz, z = divmod(gz, m["chunkSize"])
    return (cx, cz), x, z

def chunk(m, coord):
    return data["chunks"][m["chunks"]["%d,%d" % coord]]

def walkable(m, pos):
    coord, x, z = locate(m, pos)
    for layer in chunk(m, coord)["layers"]:
        tile = data["tileSets"][m["tileSet"]][layer["rows"][z][x]]
        if m["origin"][1] + layer["y"] == pos[1] and tile["surface"] and not tile.get("blocked"):
            return True
    return False

def window(m, center, radius):
    coords = {tuple(map(int, k.split(","))) for k in m["chunks"]}
    return {p for p in coords if max(abs(a-b) for a,b in zip(p, center)) <= radius}

entry = data["entry"]
assert entry["spawn"] in data["scenes"][entry["scene"]]["spawns"]
for name, s in data["scenes"].items():
    m = data["maps"][s["map"]]
    rows = {}
    for obj in s["entities"]:
        expand(obj, "", [0,0,0], rows)
    assert rows[s["camera"]][1]["Camera"]["target"] == s["player"] in rows
    for coord, key in m["chunks"].items():
        c = data["chunks"][key]
        n = m["chunkSize"]
        for layer in c["layers"]:
            assert len(layer["rows"]) == n
            for line in layer["rows"]:
                assert len(line) == n
                for code in line:
                    tile = data["tileSets"][m["tileSet"]][code]
                    if tile["surface"]:
                        assert catalog[tile["material"]]["kind"] == "Material"
        x,z = map(int, coord.split(","))
        width = n * m["tileSize"]
        offset = [a+b for a,b in zip(m["origin"], [x*width,0,z*width])]
        for obj in c["entities"]:
            expand(obj, coord + "/", offset, rows)
    doors = []
    for key, (pos, comps) in rows.items():
        for typ, field, kind in [("Sprite","atlas","SpriteAtlas"),("ParticleEmitter","effect","ParticleEffect")]:
            if typ in comps:
                assert catalog[comps[typ][field]]["kind"] == kind
        if "Portal" in comps:
            p = comps["Portal"]
            assert p["spawn"] in data["scenes"][p["scene"]]["spawns"]
            assert walkable(m, pos)
            doors.append(pos)
    for spawn in s["spawns"].values():
        assert walkable(m, spawn)
        assert all(max(abs(pos[i]-spawn[i]) for i in (0,2)) > 0.4 for pos in doors)
    if name == "village":
        assert rows["1,0/lamp/glint"][0] == [5.5,2.2,2.5]
        assert rows["1,0/lamp"][1]["Light"]["intensity"] == 4
        assert rows["0,0/lamp"][1]["Light"]["intensity"] == 2
        assert locate(m, [-0.1,0,0]) == ((-1,0),3,0)
        active, outside = set(), {}
        cfg = data["stream"]
        for x in [0,1,2] + [3]*cfg["graceTicks"]:
            active |= window(m, (x,0), cfg["loadRadius"])
            keep = window(m, (x,0), cfg["keepRadius"])
            outside = {k:outside.get(k,0)+1 for k in active-keep}
            active -= {k for k,t in outside.items() if t >= cfg["graceTicks"]}
        assert active == {(1,0),(2,0),(3,0)}
    print(name, len(rows), "authored entities, all chunks expanded")
