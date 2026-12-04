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
[ -f log.txt ] && mv -f log.txt log-previous.txt
exec > >(tee "$GAMEDIR/log.txt") 2>&1

export SDL_GAMECONTROLLERCONFIG="$sdl_controllerconfig"
# settings.txt: NVV_SCALE=0.75 draws fewer pixels (faster), NVV_VSYNC=0 shows the real speed
[ -f settings.txt ] && set -a && source ./settings.txt && set +a

$ESUDO chmod a+x "$GAMEDIR/newvegas" 2>/dev/null
$GPTOKEYB "newvegas" &
pm_platform_helper "$GAMEDIR/newvegas"
free -m
RUST_BACKTRACE=1 ./newvegas
echo "exit code $?"
free -m
pm_finish
