# Fallout: New Vegas on the TrimUI Smart Pro

*New Vegas* running natively on a TrimUI Smart Pro (Allwinner A133P, PowerVR GE8300, 1 GB RAM) with [Knulli](https://knulli.org/). No emulation and no streaming: it is a port of [New Vitas](https://github.com/elpepi21/NVForever/tree/newvitas-source), the open-source PS Vita engine.

It holds 30 FPS for nearly all of the time on the device it was made on. The only dips seen were short loading pauses.

**You need your own copy of the game** (Steam, GOG or Epic, on a Windows PC). There are no game files here, and please don't share the ones you convert.

## Install

1. Download the zip from [Releases](../../releases) and unpack it somewhere with about 25 GB free, outside the game's folder.
2. Run **Convert my game.bat**. It finds the game, reads it and makes the port's files. It took about 35 minutes on a Ryzen 5 7500F.
3. Copy everything inside the `port` folder to `roms/ports` on the card.
4. On the handheld, update the games list and start **Fallout New Vegas** from Ports. PortMaster needs to be installed.

Already installed v1.0 or v1.1? Unpack the release's small update zip into `roms/ports`, replacing the `newvegas` program. Nothing needs converting again, and your saves stay.

## Controls

| | |
|---|---|
| Left / right stick | Move / look |
| R2 / L2 | Fire / aim |
| L1 or D-pad down | Crouch |
| R1 | V.A.T.S. |
| A | Use, talk, open |
| B | Pip-Boy (hold for the light) |
| X | Reload (hold to put the gun away) |
| Y | Jump |
| D-pad up / left / right | Quick wheel / change ammo / stimpak |
| Start | Menu |

## Settings

Edit `newvegas/settings.txt` on the card:

| Setting | What it does |
|---|---|
| `NVV_SCALE=1` | 960x544. `0.75` is faster; `1.34` is the screen's own 1280x720 (untested) |
| `NVV_VSYNC=0` | `1` waits for the screen (untested) |
| `NVV_FPS=30` | The frame limit; `0` for none |
| `NVV_PRECISION=medium` | Lower-precision shaders: faster, perhaps rougher lighting |
| `NVV_SWAP_AB=1` | Swaps A with B and X with Y |

**New Vegas Speed Test** in Ports plays by itself for about four minutes and writes `newvegas/speedtest.txt`.

## Known gaps

- The intro film doesn't play.
- Only tested on one Smart Pro with Knulli Scarab. Other handhelds might work. Screens that aren't 16:9 should get black bars (untested).

## What's different from New Vitas

- The Vita's system calls are replaced by SDL2 and OpenGL ES 3 (`newvitas/src/port.rs`).
- Textures are converted to ETC2, which this chip can read (`etcconv/`), at twice the Vita version's resolution.
- Characters and weapons take light from nearby lamps indoors, and outdoor shadows are softer.
- Controls, look speed and memory limits suit the Smart Pro.

The original readme is in [README-vita.md](README-vita.md).

## Build it yourself

```bash
git clone --recurse-submodules <this repository>
bash build/build-arm.sh
```

That's the Smart Pro program, built on Windows with Git Bash, [Rust](https://rustup.rs), [Zig](https://ziglang.org) and Python. The converter tools come from `newvitas/package-cooker.ps1`, and `etcconv` is a plain `cargo build --release`.

## Credits and licence

- [New Vitas](https://github.com/elpepi21/NVForever/tree/newvitas-source), the Vita engine this is built on.
- [NVForever](https://github.com/LootJunkieAzza/NVForever), the clean-room game logic underneath it.
- [PortMaster](https://portmaster.games), whose launcher tools it uses.

GPL-3.0-or-later, like New Vitas: see [LICENSE](LICENSE). Not affiliated with or endorsed by Bethesda, ZeniMax, Microsoft, Obsidian or TrimUI.
