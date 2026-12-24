"""Downloads what shaders.sh needs: GPUI's shader source, and the part of Microsoft's
Windows SDK that holds fxc.exe, from the list Visual Studio's own installer uses. Each
file is checked against the checksum its list gives.

    python3 shaders.py <GPUI version> <folder>
"""

import hashlib
import io
import json
import sys
import tarfile
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

SDK = "Win11SDK_10.0.26100"
MSI = "Windows SDK for Windows Store Apps Tools-x86_en-us.msi"


def get(url, sha256=None):
    request = urllib.request.Request(url, headers={"User-Agent": "shader-build"})
    data = urllib.request.urlopen(request, timeout=60).read()
    if sha256 and hashlib.sha256(data).hexdigest() != sha256.lower():
        sys.exit(f"shaders.py: {url} is not the file its list describes")
    return data


version, folder = sys.argv[1], Path(sys.argv[2])

crate = "gpui_renderer_d3d11"
index = get(f"https://index.crates.io/gp/ui/{crate}").decode().splitlines()
checksum = next(e["cksum"] for e in map(json.loads, index) if e["vers"] == version)
archive = get(f"https://static.crates.io/crates/{crate}/{crate}-{version}.crate", checksum)
source = tarfile.open(fileobj=io.BytesIO(archive)).extractfile(f"{crate}-{version}/src/shaders.hlsl")
(folder / "shaders.hlsl").write_bytes(source.read())

channel = json.loads(get("https://aka.ms/vs/17/release/channel"))
listing = next(i for i in channel["channelItems"] if i["type"] == "Manifest")["payloads"][0]["url"]
sdk = next(p for p in json.loads(get(listing))["packages"] if p["id"] == SDK)
payloads = {p["fileName"].replace("\\", "/").split("/")[-1]: p for p in sdk["payloads"]}
msi = get(payloads[MSI]["url"], payloads[MSI]["sha256"])
(folder / MSI).write_bytes(msi)
# The installer names, in its own text, the archives its files are in.
cabs = [n for n in payloads if n.endswith(".cab") and n.encode() in msi]


def cab(name):
    (folder / name).write_bytes(get(payloads[name]["url"], payloads[name]["sha256"]))


with ThreadPoolExecutor(6) as pool:
    list(pool.map(cab, cabs))
