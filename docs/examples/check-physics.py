"""Small independent checks of bridge geometry and movement rules, not a physics engine."""
import json
from math import hypot, tan, radians, isclose
from pathlib import Path

data = json.loads(Path(__file__).with_name("bridge.json").read_text())
body = data["body"]
surfaces = {s["id"]:s for s in data["surfaces"]}

def inside(s,x,z):
    a,b,w,d = s["rect"]
    return a <= x < a+w and b <= z < b+d

def height(s,x,z):
    a,b,w,d = s["rect"]
    return s["y"] + s.get("riseX",0)*(x-a)/w + s.get("riseZ",0)*(z-b)/d

def allowed(src,dst,x,z,active,limit=body["maxSlopeDeg"]):
    s,t = surfaces[src],surfaces[dst]
    if dst not in active or dst not in s["links"] or src not in t["links"]:
        return False
    a,b,w,d = t["rect"]
    slope = hypot(t.get("riseX",0)/w,t.get("riseZ",0)/d)
    delta = height(t,x,z)-height(s,x,z)
    return slope <= tan(radians(limit)) and -body["snapDown"] <= delta <= body["stepUp"]

def headroom(foot,h):
    underside = surfaces["bridge"]["y"]-surfaces["bridge"]["thickness"]
    return foot+h+body["skin"] <= underside

def route(points):
    # Fixture paths cross shared edges perpendicularly at integer coordinates.
    current, visited, samples = "road", ["road"], {}
    for (a,b),(c,d) in zip(points,points[1:]):
        n = int(hypot(c-a,d-b)*20)
        for i in range(n+1):
            x,z = a+(c-a)*i/n,b+(d-b)*i/n
            if not inside(surfaces[current],x,z):
                edge_x,edge_z = round(x),round(z)
                candidates = [k for k,s in surfaces.items() if inside(s,x,z)
                              and allowed(current,k,edge_x,edge_z,surfaces)]
                assert len(candidates)==1,(current,x,z,candidates)
                current = candidates[0]
                visited.append(current)
            y = height(surfaces[current],x,z)
            if current=="road" and inside(surfaces["bridge"],x,z):
                assert headroom(y,body["height"])
            samples[x,z] = (current,y)
    return visited,samples

low,under = route(data["paths"]["under"])
high,over = route(data["paths"]["over"])
assert low==["road"] and high==["road","side","approach","ramp","bridge"]
assert under[4,2]==("road",0) and over[4,2]==("bridge",2)
assert over[4,6]==("ramp",1)
assert route(data["paths"]["over"]+data["paths"]["over"][-2::-1])[0][-4:]==high[-2::-1]
assert not allowed("road","bridge",4,2,surfaces)
assert not allowed("approach","ramp",4,8,surfaces,20)
assert not allowed("approach","ramp",4,8,{"approach"})
assert headroom(0,1.5) and not headroom(0,1.8)

def overlaps(sample):
    support,y = sample
    zone = data["zones"][0]
    top,bottom = zone["center"][1]+zone["halfExtents"][1],zone["center"][1]-zone["halfExtents"][1]
    return support==zone["support"] and y<top and bottom<y+body["height"]
assert not overlaps(under[4,2]) and overlaps(over[4,2])
pairs = [set(),{"bell"},{"bell"},set()]
assert [(b-a,a-b) for a,b in zip(pairs,pairs[1:])] == [({"bell"},set()),(set(),set()),(set(),{"bell"})]
# Swept disk against a flat face, with contact normal (-1,0).
wall = data["obstacles"][0]["min"][0]
t = (wall-body["radius"]-1)/5
assert 0<t<1 and isclose(t,0.37)
remaining = (5*(1-t),0.1*(1-t))
normal = (-1,0)
dot = sum(a*b for a,b in zip(remaining,normal))
slide = tuple(v-min(0,dot)*n for v,n in zip(remaining,normal))
assert slide[0]==0 and slide[1]>0
print("PASS", low, high, "mid-ramp",over[4,6],"pillar hit",t)
