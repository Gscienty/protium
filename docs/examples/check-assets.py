"""Exercise the example manifest. No network or engine required."""
from pathlib import Path
import json
from collections import Counter
from copy import deepcopy

manifest = json.loads(Path(__file__).with_name("assets.json").read_text())
assets = manifest["assets"]
rules = {"Material": {"shader": "Shader", "albedo": "Texture"},
         "SpriteAtlas": {"page": "Texture", "shader": "Shader"},
         "ParticleEffect": {"atlas": "SpriteAtlas"}}

def plan(table, roots):
    visiting, done, order = [], set(), []
    def visit(key):
        if key in visiting:
            raise ValueError("cycle: " + " -> ".join(visiting + [key]))
        if key in done:
            return
        if key not in table:
            raise ValueError("missing: " + key)
        visiting.append(key)
        row = table[key]
        for child in row["deps"].values():
            visit(child)
        for role, kind in rules.get(row["kind"], {}).items():
            target = row["deps"].get(role)
            if target is None or table[target]["kind"] != kind:
                raise ValueError("type: " + key + "." + role)
        visiting.pop()
        done.add(key)
        order.append(key)
    for root in roots:
        visit(root)
    return order

town, inn = (plan(assets, manifest["scenes"][s]["required"]) for s in ("town", "inn"))
optional = plan(assets, manifest["scenes"]["town"]["optional"])
assert len(town) == 7 and len(set(town + optional)) == 10
assert town.count("lit") == 1
refs = Counter(set(town + optional))
refs.update(inn)
refs.subtract(set(town + optional))
assert +refs == Counter(["inn_map", "hero_walk", "hero_png", "lit"])
for role, target, reason in [("shader", "town_map", "cycle"), ("page", "absent", "missing"),
                             ("page", "lit", "type")]:
    bad = deepcopy(assets)
    bad["hero_walk"]["deps"][role] = target
    try:
        plan(bad, ["town_map"])
    except ValueError as error:
        assert str(error).startswith(reason), error
    else:
        raise AssertionError(reason)
print("town required:", town, "retained after switch:", list(+refs))
