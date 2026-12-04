"""Makes the PortMaster package from the built program:
    python build/portmaster.py <program> <nvforever folder> <newvitas folder> <out folder>
The PR layout goes to <out>/newvegas, a zip PortMaster can install to <out>/newvegas.zip."""
import os, re, shutil, subprocess, sys, zipfile, glob
from pathlib import Path

program, nvforever, newvitas, out = map(lambda p: Path(p).resolve(), sys.argv[1:5])
here = Path(__file__).resolve().parent
pr = out / "newvegas"
game = pr / "newvegas"
if pr.exists():
    shutil.rmtree(pr)
shutil.copytree(here.parent / "portmaster", pr)

# The program: no debug data, the builder's folder name taken out, Cortex-A53 erratum fixed.
binary = game / "newvegas.aarch64"
sysroot = subprocess.run(["rustc", "--print", "sysroot"], capture_output=True, text=True, check=True).stdout.strip()
strip = glob.glob(f"{sysroot}/lib/rustlib/*/bin/rust-objcopy*")[0]
subprocess.run([strip, "--strip-all", str(program), str(binary)], check=True)
user = Path.home().name.encode()
data = re.sub(rb"(Users[\\/]+)" + re.escape(user), lambda m: m[1] + b"x" * len(user), binary.read_bytes())
assert user not in data, "the builder's name is still in the program"
binary.write_bytes(data)
subprocess.run([sys.executable, str(here / "a53scan.py"), str(binary), "--fix"], check=True)

shutil.copytree(nvforever / "schemas", game / "schemas", ignore=lambda d, n: [x for x in n if x.endswith(".md")])
(game / "settings.txt").write_bytes(b"NVV_SCALE=1\nNVV_VSYNC=0\n")

# Licences: the engine's, then every Rust package linked into the program.
lic = game / "licenses"
lic.mkdir()
shutil.copy(here.parent / "LICENSE", lic / "LICENSE.newvitas.txt")
shutil.copy(nvforever / "LICENSE", lic / "LICENSE.nvforever.txt")
sys.path.insert(0, str(nvforever / "tools/release"))
import third_party_licenses as t
pkgs = t.third_party(t.metadata(newvitas, "aarch64-unknown-linux-gnu"), ("newvitas",))
text, missing = t.render(sorted(pkgs, key=lambda p: p["name"]), "Rust", ())
assert not missing, missing
text = text.replace("NVForever's programs (fnvtool, nvforever-launcher, nvforever, nvf-viewer) are", "This program is")
(lic / "LICENSE.rust-packages.txt").write_bytes(text.encode())

for p in pr.rglob("*"):
    if p.suffix in (".sh", ".txt", ".md", ".json", ".xml"):
        p.write_bytes(p.read_bytes().replace(b"\r\n", b"\n"))

# A zip harbourmaster installs: the launcher and one folder, the metadata inside it.
with zipfile.ZipFile(out / "newvegas.zip", "w", zipfile.ZIP_DEFLATED) as z:
    for p in sorted(pr.rglob("*")):
        if p.is_file():
            r = p.relative_to(pr)
            z.write(p, r if r.parts[0] == "newvegas" or p.suffix == ".sh" else Path("newvegas") / r)
