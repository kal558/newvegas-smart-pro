## Fallout: New Vegas for PortMaster

*Fallout: New Vegas* running natively on Linux handhelds through [PortMaster](https://portmaster.games/). It uses [New Vitas](https://github.com/elpepi21/NVForever/tree/newvitas-source), an open-source clean-room engine, so there's no emulation or streaming.

It was made on a TrimUI Smart Pro (1 GB RAM, Knulli), where it holds 30 FPS nearly all of the time. Other handhelds are untested.

**You need your own copy of the game**, on a Windows PC. There are no game files here, and please don't share the ones you convert.

## Install

1. Download `newvegas.zip` from the [latest release](../../releases/latest). Put it in PortMaster's `autoinstall` folder and open PortMaster, or unpack it into `roms/ports`.
2. On the PC, download `newvegas-converter.zip` from the [converter release](../../releases/tag/converter) and unpack it somewhere with about 25 GB free, outside the game's folder.
3. Run **Convert my game.bat**. It finds the game and only reads it. It took about 35 minutes on a Ryzen 5 7500F.
4. Copy the `gamedata` folder it makes into `ports/newvegas` on the card. It's about 8 GB. Copy `gamedata`, not `cooked`: `cooked` is a half-way step whose textures many handhelds can't draw.
5. Start **Fallout New Vegas** from Ports.

Already playing an older version? Install the new zip over it and keep your saves. If your converted files are in `newvegas/data/cooked`, move them into `newvegas/gamedata`. On a Mali device (R36S, RG353, RG351 and most others besides the Smart Pro) those older files can show black or blurry textures: convert them again as below.

The controls are in the [port's readme](ports/newvegas/README.md).

## Textures look black or blurry, or "Old texture data" shows up

Your `gamedata` has textures in the old DXT format, which Mali graphics chips can't read (most PortMaster handhelds have one). The game still runs, but it decodes them slowly and at lower quality. `ports/newvegas/log.txt` says how many. To fix it:

1. Download the latest `newvegas-converter.zip` from the [converter release](../../releases/tag/converter) and unpack it.
2. If you still have the `cooked` folder from your last conversion, put it next to **Convert my game.bat** and run `Convert my game.bat -SkipCook` from a command prompt in that folder. That only redoes the textures, which is much quicker than a full conversion. Otherwise run **Convert my game.bat** as normal.
3. On the card, **delete** `ports/newvegas/gamedata`, then copy the new `gamedata` folder in. Copying over the old folder can leave old textures behind.

## This repository

It's laid out like [PortMaster's own](https://github.com/PortsMaster/PortMaster-New): the unzipped port is in `ports/newvegas`, and releases are built with PortMaster's tools in `tools`.

The engine and converter source is on the [source branch](../../tree/source).

## Licence

GPL-3.0-or-later, like New Vitas. PortMaster's tools in `tools` are MIT. Not affiliated with or endorsed by Bethesda, ZeniMax, Microsoft, Obsidian or TrimUI.
