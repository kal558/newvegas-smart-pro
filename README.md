## Fallout: New Vegas for PortMaster

*Fallout: New Vegas* running natively on Linux handhelds through [PortMaster](https://portmaster.games/). It uses [New Vitas](https://github.com/elpepi21/NVForever/tree/newvitas-source), an open-source clean-room engine, so there's no emulation or streaming.

It was made on a TrimUI Smart Pro (1 GB RAM, Knulli), where it holds 30 FPS nearly all of the time. Other handhelds are untested.

**You need your own copy of the game**, on a Windows PC. There are no game files here, and please don't share the ones you convert.

## Install

1. Download `newvegas.zip` from the [latest release](../../releases/latest). Put it in PortMaster's `autoinstall` folder and open PortMaster, or unpack it into `roms/ports`.
2. On the PC, download `newvegas-converter.zip` from the [converter release](../../releases/tag/converter) and unpack it somewhere with about 25 GB free, outside the game's folder.
3. Run **Convert my game.bat**. It finds the game and only reads it. It took about 35 minutes on a Ryzen 5 7500F.
4. Copy the `gamedata` folder it makes into `ports/newvegas` on the card. It's about 8 GB.
5. Start **Fallout New Vegas** from Ports.

Already playing an older version? Install the new zip over it and keep your saves. If your converted files are in `newvegas/data/cooked`, move them into `newvegas/gamedata`. Nothing needs converting again.

The controls are in the [port's readme](ports/newvegas/README.md).

## This repository

It's laid out like [PortMaster's own](https://github.com/PortsMaster/PortMaster-New): the unzipped port is in `ports/newvegas`, and releases are built with PortMaster's tools in `tools`.

The engine and converter source is on the [source branch](../../tree/source).

## Licence

GPL-3.0-or-later, like New Vitas. PortMaster's tools in `tools` are MIT. Not affiliated with or endorsed by Bethesda, ZeniMax, Microsoft, Obsidian or TrimUI.
