# CLAUDE.md: Fallout: New Vegas handheld port (New Vitas engine)

Notes for agents starting cold. Branch `source` holds the code; `main` is the release repo (a separate worktree).
The sister repo `~/Claude/fallout3-smart-pro` is a fork of the same engine: **every engine fix goes in both games**, same change, separate commits.
State of work and plans: `~/Claude/fnv-trimui/HANDOFF-*.md` (newest first), merge plan in `fnv-trimui/merge-plan.md`.

## Layout
- `newvitas/`: the engine (Cargo workspace). `src/` = the game binary `newvitas` (main loop, `game*.rs` gameplay, menus, HUD). Crates:
  - `nvv-esm`: lazy ESM/ESP record store
  - `nvv-mesh`: NIF models + LAND terrain to GPU-ready meshes
  - `nvv-render`: OpenGL ES2-style renderer (desktop GL on PC)
  - `nvv-phys`: player capsule + cooked collision streaming
  - `nvv-ragdoll`: ragdolls (rapier)
  - `nvv-audio`: Ogg/WAV/MP3 decode + stereo mixer
  - `nvv-game`: gameplay (combat, music in `music.rs`, ...)
  - `nvv-fos`: original-game saves (.fos) imported as save slots
  - `nvv-cooked`: file format of cooked data (incl. `ARCHIVE_LIST`)
  - `nvv-cook`: exterior cells + textures cooker
  - `nvv-cooker`: the converter driver (finds the player's game, runs every cook step)
  - `nvv-actors` / `nvv-dialogue` / `nvv-music` / `nvv-navcook`: cookers for actors (faces, races), conversations, music, navmeshes
  - `nvv-verify`: reads every cooked file with this build's types (finds stale data on PC)
- `nvforever/`: git submodule (NVForever, upstream libs used by the cookers). Don't edit.
- `build/`: `build-arm.sh` (aarch64 build), `portmaster.py` (packaging, scrubs the username), linker shims.
- `port/<game>/`, `portmaster/<game>/` (`newvegas`, `fallout3`): the PortMaster port folders and launch scripts of each game; one engine binary serves both. Package with `python build/portmaster.py <program> nvforever newvitas <out> nv|fo3`; build with `build/build-arm.sh nv|fo3`. `release/`: the user's converter launcher (`Convert my game.bat`, `convert.ps1`). `etcconv/`: texture converter.

## Build (Git Bash)
```
. ~/Claude/fnv-trimui/env.sh          # portable toolchain, sets $R
cd newvitas && cargo build --release --target-dir $R/<dir>
CARGO_TARGET_DIR=$R/target-arm bash build/build-arm.sh   # ARM device build, from repo root
```
Default PC target dir for this game: `$R/target`. In a worktree slot use its own dir (see below) so builds stay incremental.

## Running the game: ONLY through qa.sh
The user works on this PC: never start the game any other way (no visible window, no sound through the speakers).
```
bash ~/Claude/fnv-trimui/qa/qa.sh nv <name> <secs> [new|keep]
```
Env: `RUNDIR` (run folder; one per slot: a = `fnv-trimui/run-tools-nv`, b = `run-vats-nv`, c = `run-faces-nv`), `QA_EXE` (exe to test; default `$R/target/release/newvitas.exe`), `KEYS`, `RUN` (console commands, separated by `;`), `SHOT_AT`, `EXTRA` (more VAR=val).
Output: `fnv-trimui/qa/out/<name>.txt` + `qa/out/<name>/f*.png`.
To hear sound without speakers: `EXTRA="SDL_AUDIODRIVER=disk SDL_DISKAUDIOFILE=<path>.raw"` (S16 stereo 48 kHz), then measure the raw file.

## Worktree slots (use these, don't make new worktrees)
`~/Claude/wt/{a,b,c}-nv`, each with a warm target dir `$R/target-wt-{a,b,c}-nv`. Start a job with
`git checkout -B agent-<job> source` and set `QA_EXE=$R/target-wt-<slot>-nv/release/newvitas.exe` (after committing or stashing the previous job). Each slot's `nvforever` is a junction to this repo's.

## Gotchas
- `fnv-trimui/newvitas-src` is a STALE copy: never build or read from it.
- Line endings: keep each file's own (many are CRLF). Don't let an editor convert them.
- `player.moveto` onto an actor puts the camera inside it. Script `setpos`/`setangle` move the player only with the agent-tools fix.
- Built programs and zips must not contain the username: `portmaster.py` scrubs; converter zips: replace the Windows username with x's. This repo is public: never write the username or home-folder paths into tracked files; use `~`.
- Converter-side fixes need the user to re-convert: say so in the changelog.
- Commits end with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`. Don't ship a release unless asked.
