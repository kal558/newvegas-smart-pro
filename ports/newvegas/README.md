## Notes

Thanks to [elpepi21](https://github.com/elpepi21/NVForever/tree/newvitas-source) for New Vitas, the engine this port runs on, which fits the whole Mojave into a handheld's memory, and to [LootJunkieAzza](https://github.com/LootJunkieAzza/NVForever) for NVForever, the clean-room game logic underneath it.

You need Fallout: New Vegas from Steam. Convert it on a Windows PC with the steps at [newvegas-smart-pro](https://github.com/kal558/newvegas-smart-pro), then copy the converted `gamedata` folder to `ports/newvegas/gamedata/`. It needs about 8 GB on the card.

`ports/newvegas/settings.txt` can make the game draw fewer pixels on slower devices: `NVV_SCALE=0.75`.

## Controls

| Button | Action |
|--|--|
| Left stick | Move |
| Right stick | Look |
| A | Use, talk, open |
| B | Pip-Boy (hold for the light) |
| X | Reload (hold to put the gun away) |
| Y | Jump |
| L1 | Crouch |
| L2 | Aim |
| R1 | V.A.T.S. |
| R2 | Fire |
| D-Pad up | Quick wheel |
| D-Pad down | Crouch |
| D-Pad left | Change ammo |
| D-Pad right | Stimpak |
| Start | Menu |

## Compile

On Windows, in Git Bash, with Rust, Zig and Python on the PATH:

```bash
git clone --recurse-submodules --branch source https://github.com/kal558/newvegas-smart-pro.git
cd newvegas-smart-pro
rustup target add aarch64-unknown-linux-gnu
bash build/build-arm.sh
```
