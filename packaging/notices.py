"""Prints the licenses of everything that ships in annie for a system: GPUI, what GPUI
is built on, and the themes from Omarchy.

    python3 packaging/notices.py <target>
"""

import json
import re
import subprocess
import sys
from pathlib import Path

target = sys.argv[1]
command = ["cargo", "metadata", "--format-version=1", "--locked", "--filter-platform", target]
metadata = json.loads(subprocess.run(command, check=True, capture_output=True).stdout)
packages = {p["id"]: p for p in metadata["packages"]}
nodes = {n["id"]: n for n in metadata["resolve"]["nodes"]}

# What is linked into the program, not what only builds it.
root = metadata["resolve"]["root"]
shipped, queue = set(), [root]
while queue:
    for dep in nodes[queue.pop()]["deps"]:
        linked = any(kind["kind"] is None for kind in dep["dep_kinds"])
        macro = any("proc-macro" in t["kind"] for t in packages[dep["pkg"]]["targets"])
        if linked and not macro and dep["pkg"] not in shipped:
            shipped.add(dep["pkg"])
            queue.append(dep["pkg"])

print("annie is under the MIT license, in LICENSE. It is built with the libraries below,")
print("and has two fonts and the themes that come with Omarchy. Each is under its own license.\n")
texts = {}
for package in sorted((packages[i] for i in shipped), key=lambda p: (p["name"], p["version"])):
    folder = Path(package["manifest_path"]).parent
    files = [f for f in sorted(folder.iterdir()) if re.match(r"(?i)(licen[sc]e|copying|notice|unlicense)", f.name) and f.is_file()]
    name = f"{package['name']} {package['version']}"
    print(f"  {name}: {package['license'] or 'see below'}, {package['repository'] or 'https://crates.io/crates/' + package['name']}")
    for file in files:
        texts.setdefault(file.read_text(errors="replace").strip(), []).append(name)
omarchy = Path(__file__).parent.parent / "themes/omarchy/LICENSE"
texts.setdefault(omarchy.read_text().strip(), []).append("The themes in themes/omarchy")
for font in sorted((Path(__file__).parent.parent / "assets/fonts").glob("LICENSE-*.txt")):
    texts.setdefault(font.read_text().strip(), []).append(f"The font {font.stem.removeprefix('LICENSE-')}")
for text, names in texts.items():
    print("\n" + "=" * 88 + "\n" + ", ".join(names) + "\n" + "-" * 88 + "\n\n" + text)
print()
