//! Which game this is (Fallout: New Vegas or Fallout 3) and everything that differs between
//! them as plain values: the plugin list, the root worldspace, where the new game starts, the
//! texts, the Steam app. The engine is one codebase; the game is chosen at run time, once, at
//! the start ([`GameInfo::set`]), from the cooked data's `game.txt` (written by `nvv-cooker`),
//! else from the plugins found in the game's Data folder, else New Vegas.
//!
//! Every other crate reads [`current`]; before any `set` that is New Vegas, so tests and the
//! small dev tools work without setup.

use std::path::Path;
use std::sync::OnceLock;

/// The file of the cooked folder naming the game: `game=nv` or `game=fo3`.
pub const FILE: &str = "game.txt";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameKind {
    Nv,
    Fo3,
}

/// A place the map-jump button visits: name, world x, y and heading (radians clockwise from north).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub name: &'static str,
    pub x: f32,
    pub y: f32,
    pub heading: f32,
}

#[derive(Debug)]
pub struct GameInfo {
    pub kind: GameKind,
    /// `nv` or `fo3`: the value of `game=` in `game.txt`, `--game` and `NVV_GAME`.
    pub id: &'static str,
    /// The game's name as the player knows it.
    pub title: &'static str,
    /// The window's title.
    pub window_title: &'static str,
    /// The profile's label with no mods.
    pub no_mods_label: &'static str,
    /// The master plugin; the game is installed where this is.
    pub esm_name: &'static str,
    /// The plugins played, in load order (the add-ons and packs are used when present).
    pub load_order: &'static [&'static str],
    /// The root worldspace (WastelandNV 0xDA726, Wasteland 0x3C).
    pub wasteland: u32,
    pub wasteland_edid: &'static str,
    /// The root worldspace's name when the game's text has none.
    pub wasteland_name: &'static str,
    /// "the Mojave", "the Wasteland": the loading screen's wording.
    pub region: &'static str,
    /// The cell the new game starts in (Goodsprings, Vault 101).
    pub start_grid: (i32, i32),
    /// The height the start position is given when the ground is not known.
    pub start_z: f32,
    /// The benchmark's teleport (world x, y, z).
    pub bench_pos: [f32; 3],
    /// The places the map-jump button visits.
    pub places: &'static [Spot],
    /// The player's name when the game has none.
    pub default_name: &'static str,
    /// Steam's app of the game (its achievement schema).
    pub steam_app: &'static str,
    /// A weapon's Editor ID the first-person cook is shown on.
    pub test_weapon: &'static str,
    /// The folder the distant land's meshes are in (`meshes\landscape\lod\<this>`).
    pub lod_folder: &'static str,
    /// The HUD colour a new settings file starts with.
    pub hud_color: u8,
    /// The port's folder name on the card (`ports/<this>`).
    pub port_dir: &'static str,
    /// What the player wears in the first-person cook: the outfit and the Pip-Boy (ARMO).
    pub worn: [u32; 2],
    /// The opening's waking-up clip.
    pub wakeup_clip: &'static str,
    /// The package the player runs while waking up in the opening.
    pub wakeup_package: &'static str,
    /// An actor value (code) the game has no skill for, left out of the skill lists.
    pub hidden_skill: u16,
    /// Healing items besides stimpaks the hotkeys fill in (ALCH ids of New Vegas).
    pub extra_heal: Option<u32>,
    /// Folders the Epic Games Store puts the game in.
    pub epic_dirs: &'static [&'static str],
    /// Folders under Steam's `steamapps/common`.
    pub steam_dirs: &'static [&'static str],
    /// Registry keys (and their value) of the game's installers (Bethesda, GOG).
    pub registry: &'static [(&'static str, &'static str)],
}

const FRAC_PI_2: f32 = std::f32::consts::FRAC_PI_2;

static NV: GameInfo = GameInfo {
    kind: GameKind::Nv,
    id: "nv",
    title: "Fallout: New Vegas",
    window_title: "New Vegas",
    no_mods_label: "Fallout: New Vegas (no mods)",
    esm_name: "FalloutNV.esm",
    load_order: &[
        "FalloutNV.esm",
        "DeadMoney.esm",
        "HonestHearts.esm",
        "OldWorldBlues.esm",
        "LonesomeRoad.esm",
        "GunRunnersArsenal.esm",
        "ClassicPack.esm",
        "MercenaryPack.esm",
        "TribalPack.esm",
        "CaravanPack.esm",
    ],
    wasteland: 0x000D_A726,
    wasteland_edid: "WastelandNV",
    wasteland_name: "Mojave Wasteland",
    region: "the Mojave",
    start_grid: (-18, 0),
    start_z: 8400.0,
    bench_pos: [-71680.0, 300.0, 8248.0],
    places: &[
        Spot { name: "Goodsprings", x: -18.0 * 4096.0 + 2048.0, y: 300.0, heading: FRAC_PI_2 },
        Spot { name: "Lake Mead (Boulder Beach)", x: 53248.0, y: 38912.0, heading: FRAC_PI_2 },
    ],
    default_name: "Courier",
    steam_app: "22380",
    test_weapon: "WeapNV9mmPistol",
    lod_folder: "wastelandnv",
    hud_color: 0,
    port_dir: "newvegas",
    worn: [0x0010_4184, 0x0001_5038],
    wakeup_clip: "meshes\\characters\\_male\\idleanims\\specialidle_nvcg01playerwakeup.kf",
    wakeup_package: "VCG01PlayerSection0",
    hidden_skill: 33,
    extra_heal: Some(0x000C_B546),
    epic_dirs: &["FalloutNewVegas", "Fallout New Vegas", "FalloutNV"],
    steam_dirs: &["Fallout New Vegas"],
    registry: &[
        (r"HKLM\SOFTWARE\WOW6432Node\Bethesda Softworks\FalloutNV", "Installed Path"),
        (r"HKLM\SOFTWARE\Bethesda Softworks\FalloutNV", "Installed Path"),
        (r"HKLM\SOFTWARE\WOW6432Node\GOG.com\Games\1454587428", "path"),
        (r"HKLM\SOFTWARE\GOG.com\Games\1454587428", "path"),
    ],
};

static FO3: GameInfo = GameInfo {
    kind: GameKind::Fo3,
    id: "fo3",
    title: "Fallout 3",
    window_title: "Fallout 3",
    no_mods_label: "Fallout 3 (no mods)",
    esm_name: "Fallout3.esm",
    load_order: &["Fallout3.esm", "Anchorage.esm", "ThePitt.esm", "BrokenSteel.esm", "PointLookout.esm", "Zeta.esm"],
    wasteland: 0x0000_003C,
    wasteland_edid: "Wasteland",
    wasteland_name: "Capital Wasteland",
    region: "the Wasteland",
    start_grid: (-4, -4),
    start_z: 14500.0,
    bench_pos: [-14600.0, -13900.0, 14400.0],
    places: &[
        Spot { name: "Vault 101", x: -14500.0, y: -14100.0, heading: FRAC_PI_2 },
        Spot { name: "Megaton", x: -3000.0, y: -20800.0, heading: FRAC_PI_2 },
    ],
    default_name: "Lone Wanderer",
    steam_app: "22370",
    test_weapon: "Weap10mmPistol",
    lod_folder: "wasteland",
    hud_color: 1,
    port_dir: "fallout3",
    worn: [0x0000_431E, 0x0001_5038],
    wakeup_clip: "meshes\\characters\\_male\\idleanims\\cg04playerwaking.kf",
    wakeup_package: "CG04PlayerSection0",
    hidden_skill: 44,
    extra_heal: None,
    epic_dirs: &["Fallout3GOTY", "Fallout3", "Fallout 3 GOTY", "Fallout 3"],
    steam_dirs: &["Fallout 3 goty", "Fallout 3"],
    registry: &[
        (r"HKLM\SOFTWARE\WOW6432Node\Bethesda Softworks\Fallout3", "Installed Path"),
        (r"HKLM\SOFTWARE\Bethesda Softworks\Fallout3", "Installed Path"),
        (r"HKLM\SOFTWARE\WOW6432Node\GOG.com\Games\1454315831", "path"),
        (r"HKLM\SOFTWARE\GOG.com\Games\1454315831", "path"),
    ],
};

static CURRENT: OnceLock<&'static GameInfo> = OnceLock::new();

impl GameInfo {
    pub fn nv() -> &'static GameInfo {
        &NV
    }

    pub fn fo3() -> &'static GameInfo {
        &FO3
    }

    /// The game of a `game.txt` value or a `--game` argument: `nv`, `fo3` (and the long names).
    pub fn parse(s: &str) -> Option<&'static GameInfo> {
        match s.trim().to_ascii_lowercase().as_str() {
            "nv" | "fnv" | "newvegas" | "new_vegas" => Some(&NV),
            "fo3" | "f3" | "fallout3" | "fallout_3" => Some(&FO3),
            _ => None,
        }
    }

    /// The game a cooked folder says (`game=` of its `game.txt`).
    pub fn from_game_txt(dir: &Path) -> Option<&'static GameInfo> {
        let text = std::fs::read_to_string(dir.join(FILE)).ok()?;
        text.lines().filter_map(|l| l.trim().strip_prefix("game=")).find_map(GameInfo::parse)
    }

    /// The game whose master plugin is in `dir` (a Data folder, or a game folder holding one);
    /// Fallout 3's wins only when New Vegas's is not there.
    pub fn detect_data(dir: &Path) -> Option<&'static GameInfo> {
        [&NV, &FO3].into_iter().find(|g| dir.join(g.esm_name).is_file() || dir.join("Data").join(g.esm_name).is_file())
    }

    /// The game of a cooked folder made before `game.txt`: its first world (`worlds.txt`).
    pub fn detect_worlds(dir: &Path) -> Option<&'static GameInfo> {
        let text = std::fs::read_to_string(dir.join(crate::worlds::FILE)).ok()?;
        let first = text.lines().next()?.split(' ').next()?.strip_prefix('W')?;
        let id = u32::from_str_radix(first, 16).ok()?;
        [&NV, &FO3].into_iter().find(|g| g.wasteland == id)
    }

    /// The game to play: the cooked folder's `game.txt`, else the plugins in the game's Data
    /// folder, else its first world, else New Vegas.
    pub fn load_with(cooked: &Path, data: &Path) -> &'static GameInfo {
        Self::from_game_txt(cooked).or_else(|| Self::detect_data(data)).or_else(|| Self::detect_worlds(cooked)).unwrap_or(&NV)
    }

    /// [`load_with`](Self::load_with) for a cooked folder whose Data folder is not at hand: the
    /// game's folder next to it is tried (`../Data`).
    pub fn load(cooked: &Path) -> &'static GameInfo {
        let data = cooked.parent().map(|p| p.join("Data")).unwrap_or_default();
        Self::load_with(cooked, &data)
    }

    /// Fixes the game of this run; only the first call counts. True when it was this one.
    pub fn set(info: &'static GameInfo) -> bool {
        CURRENT.set(info).is_ok()
    }

    /// The text of `game.txt` for this game.
    pub fn game_txt(&self) -> String {
        format!("game={}\n", self.id)
    }

    /// Whether this is Fallout 3.
    pub fn is_fo3(&self) -> bool {
        self.kind == GameKind::Fo3
    }

    /// The first start position of the new game (world x, y).
    pub fn start_xy(&self) -> (f32, f32) {
        (self.start_grid.0 as f32 * 4096.0 + 2048.0, self.start_grid.1 as f32 * 4096.0 + 300.0)
    }
}

/// The game of this run: what was [`set`](GameInfo::set), else New Vegas.
pub fn current() -> &'static GameInfo {
    CURRENT.get().copied().unwrap_or(&NV)
}

/// The root worldspace of this run's game.
pub fn wasteland() -> u32 {
    current().wasteland
}

/// For the game and its cookers: fixes the game of this run from the cooked folder and the game's
/// Data folder (see [`GameInfo::load_with`]; the environment's `NVV_GAME` overrides) and returns it.
pub fn init(cooked: &Path, data: &Path) -> &'static GameInfo {
    let info = std::env::var("NVV_GAME").ok().as_deref().and_then(GameInfo::parse).unwrap_or_else(|| GameInfo::load_with(cooked, data));
    GameInfo::set(info);
    current()
}

/// For the cook tools (each gets the Data folder and the cooked folder among its arguments):
/// the game by `--game nv|fo3` (taken out of `args`), else `NVV_GAME` (`nvv-cooker` sets it for
/// the tools it runs), else a `game.txt` or plugin in one of `dirs`, else New Vegas.
pub fn init_tool(args: &mut Vec<String>, dirs: &[&Path]) -> &'static GameInfo {
    let mut chosen = None;
    while let Some(i) = args.iter().position(|a| a == "--game") {
        let value = args.get(i + 1).cloned().unwrap_or_default();
        match GameInfo::parse(&value) {
            Some(g) => {
                chosen = Some(g);
                args.drain(i..i + 2);
            }
            None => break, // not a game's id (nvv-cooker's --game is a folder): left for the tool
        }
    }
    let info = chosen
        .or_else(|| std::env::var("NVV_GAME").ok().as_deref().and_then(GameInfo::parse))
        .or_else(|| dirs.iter().find_map(|d| GameInfo::from_game_txt(d)))
        .or_else(|| dirs.iter().find_map(|d| GameInfo::detect_data(d)))
        .or_else(|| dirs.iter().find_map(|d| GameInfo::detect_worlds(d)))
        .unwrap_or(&NV);
    GameInfo::set(info);
    current()
}

/// [`init_tool`] with the folders among the tool's own arguments (its Data and cooked folders).
pub fn init_tool_args(args: &mut Vec<String>) -> &'static GameInfo {
    let dirs: Vec<std::path::PathBuf> = args.iter().map(std::path::PathBuf::from).filter(|p| p.is_dir()).collect();
    let refs: Vec<&Path> = dirs.iter().map(|p| p.as_path()).collect();
    init_tool(args, &refs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_two_profiles() {
        let (nv, fo3) = (GameInfo::nv(), GameInfo::fo3());
        assert_eq!((nv.kind, nv.esm_name, nv.wasteland, nv.start_grid), (GameKind::Nv, "FalloutNV.esm", 0x000D_A726, (-18, 0)));
        assert_eq!((fo3.kind, fo3.esm_name, fo3.wasteland, fo3.start_grid), (GameKind::Fo3, "Fallout3.esm", 0x3C, (-4, -4)));
        assert_eq!(nv.load_order.len(), 10);
        assert_eq!(fo3.load_order, ["Fallout3.esm", "Anchorage.esm", "ThePitt.esm", "BrokenSteel.esm", "PointLookout.esm", "Zeta.esm"]);
        assert_eq!((fo3.steam_app, fo3.default_name, fo3.hud_color, fo3.start_z, fo3.lod_folder), ("22370", "Lone Wanderer", 1, 14500.0, "wasteland"));
        assert_eq!((fo3.places[0].name, fo3.places[1].name), ("Vault 101", "Megaton"));
        assert_eq!(nv.load_order[0], nv.esm_name);
        assert_eq!(fo3.load_order[0], fo3.esm_name);
        assert_eq!(nv.start_xy(), (-71680.0, 300.0));
        assert_eq!(nv.places[0].x, nv.start_xy().0);
    }

    #[test]
    fn parses_names() {
        assert_eq!(GameInfo::parse("fo3").map(|g| g.kind), Some(GameKind::Fo3));
        assert_eq!(GameInfo::parse(" NV\n").map(|g| g.kind), Some(GameKind::Nv));
        assert!(GameInfo::parse("C:\\Games\\Fallout 3").is_none());
    }

    #[test]
    fn reads_game_txt_then_plugins_then_worlds() {
        let dir = std::env::temp_dir().join(format!("nvv-gameinfo-{}", std::process::id()));
        let (cooked, data) = (dir.join("cooked"), dir.join("Data"));
        std::fs::create_dir_all(&cooked).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        // Nothing: New Vegas.
        assert_eq!(GameInfo::load_with(&cooked, &data).kind, GameKind::Nv);
        // The plugin in the Data folder.
        std::fs::write(data.join("Fallout3.esm"), b"x").unwrap();
        assert_eq!(GameInfo::load_with(&cooked, &data).kind, GameKind::Fo3);
        assert_eq!(GameInfo::load(&cooked).kind, GameKind::Fo3, "../Data of the cooked folder");
        // game.txt beats the plugins.
        std::fs::write(cooked.join(FILE), GameInfo::nv().game_txt()).unwrap();
        assert_eq!(GameInfo::load_with(&cooked, &data).kind, GameKind::Nv);
        std::fs::write(cooked.join(FILE), "game=fo3\n").unwrap();
        assert_eq!(GameInfo::load_with(&cooked, &dir.join("none")).kind, GameKind::Fo3);
        // An old cook: its first world.
        std::fs::remove_file(cooked.join(FILE)).unwrap();
        std::fs::remove_file(data.join("Fallout3.esm")).unwrap();
        std::fs::write(cooked.join(crate::worlds::FILE), "W0000003C Wasteland 1,0,0,0,0 R0000003C Capital Wasteland\n").unwrap();
        assert_eq!(GameInfo::load_with(&cooked, &data).kind, GameKind::Fo3);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_game_argument_of_a_tool() {
        let mut args: Vec<String> = ["--world", "3C", "--game", "fo3", "x"].iter().map(|s| s.to_string()).collect();
        let mut with_folder: Vec<String> = ["--game", "C:\\Fallout 3"].iter().map(|s| s.to_string()).collect();
        // (current() is process-wide: only the parsing is checked here, not set.)
        let i = args.iter().position(|a| a == "--game").unwrap();
        assert_eq!(GameInfo::parse(&args[i + 1]).map(|g| g.id), Some("fo3"));
        args.drain(i..i + 2);
        assert_eq!(args, ["--world", "3C", "x"]);
        assert!(GameInfo::parse(&with_folder.remove(1)).is_none());
    }
}
