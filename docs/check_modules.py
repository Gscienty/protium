"""Validate the dependency order documented in modules.md."""
from pathlib import Path

seen = set()
for line_no, line in enumerate(Path(__file__).with_name("modules.md").read_text().splitlines(), 1):
    if not line.startswith("| ") or line.startswith("| 文件"):
        continue
    path, deps, description = (s.strip() for s in line.strip("|").split("|"))
    name = path.split("/")[-1]
    missing = set() if deps == "-" else set(deps.split(", ")) - seen
    if name in seen or missing or not description:
        raise SystemExit(f"line {line_no}: {name}, duplicate={name in seen}, unresolved={sorted(missing)}")
    seen.add(name)
if "start" not in seen:
    raise SystemExit("Missing web/start")
print(f"{len(seen)} modules in dependency order")
