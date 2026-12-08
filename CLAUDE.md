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
- `port/`, `portmaster/`: the PortMaster port folders and launch scripts. `release/`: the user's converter launcher (`Convert my game.bat`, `convert.ps1`). `etcconv/`: texture converter.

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

## Next session plan (written 2026-12-08; details in fnv-trimui/HANDOFF-2026-12-08.md)
1. Wait for the user's device test of the `unify` builds (already on the SD card, old builds kept as `*.aarch64.bak`). Do not re-copy or re-verify them.
2. On the user's OK: merge `unify` into `source` (newvegas-smart-pro), one `main` with ports/newvegas + ports/fallout3 and one release workflow for both zips (dry-run tag first), then archive fallout3-smart-pro with a pointer README.
3. Run the new converter for each game once and confirm `game.txt` is written.
4. Before any ship: full sound check (Pip-Boy, doors, pickups, menu clicks, melee) via the disk audio driver; changelog says to re-convert (kids' size, indoor water, FO3 voices, Pip-Boy sounds, faces).
5. Then, one at a time: Lake Mead streaks (far LOD skirts under water), FO3 baby collision capsule/step-up, NV red-nose check after a re-cook, speed (fewer draw calls; music decoding off the main thread).
6. Later: FO3 rules as a runtime struct in an NVForever fork, so one binary serves both games.

## Spend fewer tokens (the user pays per window; follow these)
- Start from this file and the newest handoff. Don't reread old transcripts or re-derive what a handoff states.
- Never read big files whole (src/world.rs is 11k lines): `grep -n`, then `sed -n a,bp`. `git diff --stat` before any full diff.
- Screenshots: compare numerically first (PIL); only view the frames that differ, cropped or scaled to ~480 px wide.
- Logs: grep/tail; never cat a whole qa log.
- Builds and long runs in the background with output filtered to `^error|Finished`.
- Subagents: Sonnet by default, Haiku for QA sweeps, Opus only when Sonnet is stuck; one at a time unless the jobs are truly independent; briefs point here instead of repeating rules; reports capped at ~150 words with file paths, not prose.
- One check per fact: trust verified hashes and committed notes; don't re-verify the same copy or build.
- Batch work so each build/test cycle covers several fixes; ship in batches, not per fix.
- Keep sessions short: at ~50% context, write the handoff and start a fresh session.
