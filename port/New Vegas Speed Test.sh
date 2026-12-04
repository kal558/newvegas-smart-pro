#!/bin/bash

XDG_DATA_HOME=${XDG_DATA_HOME:-$HOME/.local/share}

if [ -d "/opt/system/Tools/PortMaster/" ]; then
  controlfolder="/opt/system/Tools/PortMaster"
elif [ -d "/opt/tools/PortMaster/" ]; then
  controlfolder="/opt/tools/PortMaster"
elif [ -d "$XDG_DATA_HOME/PortMaster/" ]; then
  controlfolder="$XDG_DATA_HOME/PortMaster"
else
  controlfolder="/roms/ports/PortMaster"
fi

source $controlfolder/control.txt
[ -f "${controlfolder}/mod_${CFW_NAME}.txt" ] && source "${controlfolder}/mod_${CFW_NAME}.txt"
get_controls

GAMEDIR=/$directory/ports/newvegas
cd "$GAMEDIR" || exit 1
# the last run's log is kept, in case this one is a retry
[ -f speedtest.txt ] && mv -f speedtest.txt speedtest-previous.txt
exec > >(tee "$GAMEDIR/speedtest.txt") 2>&1

export SDL_GAMECONTROLLERCONFIG="$sdl_controllerconfig"
# settings.txt: NVV_SCALE=0.75 draws fewer pixels (faster), NVV_VSYNC=0 shows the real speed
[ -f settings.txt ] && set -a && source ./settings.txt && set +a

$ESUDO chmod a+x "$GAMEDIR/newvegas.aarch64" 2>/dev/null
$GPTOKEYB "newvegas" &
pm_platform_helper "$GAMEDIR/newvegas.aarch64"
free -m
for s in 1 1.34; do
  echo "=== SCALE $s"
  NVV_VSYNC=0 NVV_SCALE=$s NVV_BENCH=1 NVV_FPS=0 RUST_BACKTRACE=1 ./newvegas.aarch64
done
echo "exit code $?"
free -m
pm_finish
