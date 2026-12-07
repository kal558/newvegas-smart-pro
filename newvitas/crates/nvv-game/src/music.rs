//! Location music, as NVForever reads the records (docs/spec-notes/audio.md §4) from
//! `cooked/music/music.txt` (made by `nvv-music`):
//!
//! 1. of the audio markers of the player's place whose radius reaches the player, the one
//!    the player is deepest inside (distance over radius); ties to the first listed;
//! 2. one of its controller's location sets, picked at random on entering and kept;
//! 3. day or night by the controller's two hours;
//! 4. the outer stem sounds within the set's outer boundary, the middle and inner ones
//!    are added within theirs (a marker that does not use its controller's values gives
//!    the two inner boundaries itself, as the fraction of the way in from the edge);
//! 5. each stem at 10^(dB / 20), layers and set changes faded over the set's layer
//!    crossfade time.
//!
//! A battle (the caller says when: creatures after the player) plays a battle set over it
//! (audio.md §13.2): one of the marker's controller's battle sets, else the desert
//! region's, picked at random; its intro take and its loop start together, the loop and the
//! place's music cross over the set's fade-out time; when the battle is over (no fight for
//! [`BATTLE_STOP`] seconds) the outro plays, the loop fades out, and the place's music comes
//! back after the set's recovery time.
//!
//! The three stems of a set play together from the same moment and keep together (a
//! silent stem is moved on without being decoded, `nvv_audio`). They are read from the
//! card on a worker.
//!
//! Where no marker reaches, the place's music type plays (`type` lines: an interior's
//! CELL `XCMO`, a worldspace's WRLD `ZNAM`; audio.md §13.2, NVForever music.rs "Cells and
//! worldspaces"): one of its files at random, once (`ANAM` 0), then after a pause another.
//! Fallout 3 has no audio markers: its music is all music types, and the open Capital
//! Wasteland names none (Wasteland has no `ZNAM`, its regions only `RDMD` Default), so in
//! a game cooked without markers an exterior with no type of its own plays the
//! `type default` line (the music type `DefaultExplore`, Fallout3.esm 0x00090908: the
//! `explore\` folder) [hypothesis: the original's Default music in the open is its explore
//! music; interiors without a type stay quiet]. New Vegas' cooked music has no `type`
//! lines (its types' folders are not shipped), so nothing changes there.

use glam::Vec3;
use nvv_audio::Shared;
use nvv_cooked::interiors::Place;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};

/// The mixer if it is free now: the audio thread holds it while it mixes (up to ~7 ms on the
/// Vita, observed 2026-11-28), and the main thread should not wait for it; the levels are
/// set again the next frame.
fn try_mixer(m: &Shared) -> Option<MutexGuard<'_, nvv_audio::Mixer>> {
    match m.try_lock() {
        Ok(g) => Some(g),
        Err(TryLockError::Poisoned(p)) => Some(p.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    }
}

/// Music volume [hypothesis: to taste until the game's settings are in].
pub const MUSIC_GAIN: f32 = 1.0;
/// How often the marker is looked for (seconds).
const CHECK: f32 = 0.5;
/// A battle ends this long after the last fighting (`fCombatMusicStopTime`).
pub const BATTLE_STOP: f32 = 3.0;
/// Intro and outro takes: 2D sounds at 9 dB of attenuation [observed: their SOUN].
const STINGER_GAIN: f32 = 0.355;
/// A music type's piece fades in and out over this (NVForever's `DEFAULT_FADE`).
const TYPE_FADE: f32 = 3.0;
/// Seconds of quiet between two pieces of a music type, at least and at most [design].
const TYPE_PAUSE: (f32, f32) = (20.0, 60.0);
/// The music type an exterior without its own plays in a game without audio markers
/// (Fallout3.esm `DefaultExplore`), when music.txt has no `type default` line.
const DEFAULT_EXPLORE: u32 = 0x0009_0908;

/// A piece of a music type playing: the type's files (what it is), the mixer's id (set by
/// the worker that starts it) and its level.
struct TypePiece {
    files: Vec<String>,
    id: Arc<Mutex<Option<u32>>>,
    gain: f32,
    now: f32,
}

struct BattleSet {
    file: String,
    db: f32,
    fade: f32,
    recovery: f32,
    intro: Vec<String>,
    outro: Vec<String>,
}

/// The battle music playing: its set, the loop's mixer id (filled in by its worker), its
/// level now and wanted, and whether it is ending.
struct Battle {
    set: u32,
    id: Arc<Mutex<Option<u32>>>,
    now: f32,
    want: f32,
    rate: f32,
    over: bool,
}

struct Set {
    crossfade: f32,
    /// Day outer, middle, inner; night outer, middle, inner: (file, dB, boundary %).
    stems: [Option<(String, f32, f32)>; 6],
}

struct Ctrl {
    day: f32,
    night: f32,
    sets: Vec<u32>,
}

impl Ctrl {
    fn is_day(&self, hour: f32) -> bool {
        if self.day <= self.night {
            hour >= self.day && hour < self.night
        } else {
            !(hour >= self.night && hour < self.day)
        }
    }
}

struct Marker {
    place: Place,
    pos: Vec3,
    radius: f32,
    ctrl: u32,
    use_ctrl: bool,
    layer2: f32,
    layer3: f32,
}

/// A set playing: its three stems' mixer ids (filled in by the worker that reads them), the
/// gains wanted and those now, and whether it is going away.
struct Playing {
    marker: usize,
    set: u32,
    night: bool,
    ids: Arc<Mutex<Option<[Option<u32>; 3]>>>,
    want: [f32; 3],
    now: [f32; 3],
    rate: f32,
    leaving: bool,
}

pub struct Music {
    mixer: Shared,
    dir: PathBuf,
    sets: HashMap<u32, Set>,
    ctrls: HashMap<u32, Ctrl>,
    markers: Vec<Marker>,
    playing: Vec<Playing>,
    battle_sets: HashMap<u32, BattleSet>,
    /// Battle lists by controller; key 0 is the desert region's (where no marker has one).
    battle_lists: HashMap<u32, Vec<u32>>,
    battle: Option<Battle>,
    /// Seconds since the caller last said there was fighting.
    calm: f32,
    /// The place's music level (0 while a battle plays, back after its recovery).
    duck: f32,
    duck_rate: f32,
    /// Seconds before the place's music may come back after a battle.
    recovering: f32,
    /// The Pip-Boy's radio is on: the place's music is turned down (`crate::radio`).
    pub radio_on: bool,
    /// The player died: the music stops (NVForever music.rs: "the player died: the music
    /// stops", and the death's sting plays) until the game loads again.
    pub hushed: bool,
    /// The marker heard last and the set picked for it.
    picked: Option<(usize, u32)>,
    check: f32,
    rng: u32,
    /// Script music (PlayMusic): each music type's ANAM and files (`script` lines), and
    /// the mixer's id of the one playing (set by the worker that starts it).
    scripts: HashMap<u32, (f32, Vec<String>)>,
    script_playing: std::sync::Arc<std::sync::Mutex<Option<u32>>>,
    /// The places' music types (`type` lines): dB and files.
    types: HashMap<Place, (f32, Vec<String>)>,
    /// An exterior's music type where neither a marker nor its own type is, in a game
    /// cooked without markers (see the module notes).
    default_type: Option<(f32, Vec<String>)>,
    /// The music type's piece playing, those fading out, and the pause before the next.
    piece: Option<TypePiece>,
    pieces_out: Vec<TypePiece>,
    type_wait: f32,
}

fn place_of(s: &str) -> Option<Place> {
    let v = u32::from_str_radix(s.get(1..)?, 16).ok()?;
    match s.as_bytes().first()? {
        b'W' => Some(Place::Exterior(v)),
        b'I' => Some(Place::Interior(v)),
        _ => None,
    }
}

impl Music {
    /// Reads `music/music.txt` under the cooked folder; None without it.
    pub fn load(dir: &Path, mixer: Shared) -> Option<Music> {
        let text = std::fs::read_to_string(dir.join("music").join("music.txt")).ok()?;
        let hex = |s: &str| u32::from_str_radix(s, 16).ok();
        let (mut sets, mut ctrls, mut markers) = (HashMap::new(), HashMap::new(), Vec::new());
        let (mut battle_sets, mut battle_lists) = (HashMap::new(), HashMap::new());
        let mut scripts: HashMap<u32, (f32, Vec<String>)> = HashMap::new();
        let mut types: HashMap<Place, (f32, Vec<String>)> = HashMap::new();
        let mut default_type: Option<(f32, Vec<String>)> = None;
        let takes = |s: &str| if s == "-" { Vec::new() } else { s.split(',').map(|f| format!("sound/{f}")).collect::<Vec<_>>() };
        for l in text.lines() {
            let f: Vec<&str> = l.split(' ').collect();
            match f.first().copied() {
                Some("set") if f.len() >= 21 => {
                    let mut stems: [Option<(String, f32, f32)>; 6] = Default::default();
                    for (k, stem) in stems.iter_mut().enumerate() {
                        let (file, db, b) = (f[3 + k * 3], f[4 + k * 3].parse().unwrap_or(0.0), f[5 + k * 3].parse().unwrap_or(100.0));
                        if file != "-" {
                            *stem = Some((file.to_string(), db, b));
                        }
                    }
                    if let Some(id) = hex(f[1]) {
                        sets.insert(id, Set { crossfade: f[2].parse().unwrap_or(9.0), stems });
                    }
                }
                Some("ctrl") if f.len() >= 4 => {
                    if let Some(id) = hex(f[1]) {
                        ctrls.insert(id, Ctrl { day: f[2].parse().unwrap_or(6.0), night: f[3].parse().unwrap_or(23.9), sets: f.get(4).map_or(Vec::new(), |s| s.split(',').filter_map(hex).collect()) });
                    }
                }
                Some("marker") if f.len() >= 11 => {
                    // Initially disabled markers wait for scripts that enable them: left out.
                    if f[10] == "1" {
                        continue;
                    }
                    let (Some(place), Some(ctrl)) = (place_of(f[1]), hex(f[6])) else { continue };
                    let n = |i: usize| f[i].parse::<f32>().unwrap_or(0.0);
                    markers.push(Marker { place, pos: Vec3::new(n(2), n(3), n(4)), radius: n(5), ctrl, use_ctrl: f[7] == "1", layer2: n(8), layer3: n(9) });
                }
                Some("bset") if f.len() >= 8 => {
                    if let Some(id) = hex(f[1]) {
                        let n = |i: usize| f[i].parse::<f32>().unwrap_or(0.0);
                        battle_sets.insert(id, BattleSet { file: f[2].to_string(), db: n(3), fade: n(4).max(0.5), recovery: n(5).max(0.0), intro: takes(f[6]), outro: takes(f[7]) });
                    }
                }
                Some("script") if f.len() >= 4 => {
                    if let Some(id) = hex(f[1]) {
                        let files = if f[3] == "-" { Vec::new() } else { f[3].split(',').map(str::to_string).collect() };
                        scripts.insert(id, (f[2].parse().unwrap_or(0.0), files));
                    }
                }
                Some("battle") if f.len() >= 3 => {
                    let key = if f[1] == "default" { Some(0) } else { hex(f[1]) };
                    if let Some(k) = key {
                        battle_lists.insert(k, f[2].split(',').filter_map(hex).collect::<Vec<u32>>());
                    }
                }
                Some("type") if f.len() >= 4 => {
                    let files: Vec<String> = f[3].split(',').filter(|s| !s.is_empty() && *s != "-").map(str::to_string).collect();
                    if files.is_empty() {
                        continue;
                    }
                    let db = f[2].parse().unwrap_or(0.0);
                    if f[1] == "default" {
                        default_type = Some((db, files));
                    } else if let Some(p) = place_of(f[1]) {
                        types.insert(p, (db, files));
                    }
                }
                _ => {}
            }
        }
        // Fallout 3's cooks before `type default`: its DefaultExplore from the script list.
        if default_type.is_none() {
            default_type = scripts.get(&DEFAULT_EXPLORE).filter(|(_, f)| !f.is_empty()).cloned();
        }
        // Only a game without audio markers plays it (New Vegas' Mojave is markers').
        if !markers.is_empty() {
            default_type = None;
        }
        Some(Music {
            mixer,
            dir: dir.to_path_buf(),
            sets,
            ctrls,
            markers,
            playing: Vec::new(),
            battle_sets,
            battle_lists,
            battle: None,
            calm: BATTLE_STOP,
            duck: 1.0,
            duck_rate: 1.0 / 3.0,
            recovering: 0.0,
            radio_on: false,
            hushed: false,
            picked: None,
            check: 0.0,
            rng: 0x9e37_79b9,
            scripts,
            script_playing: Default::default(),
            types,
            default_type,
            piece: None,
            pieces_out: Vec::new(),
            type_wait: 0.0,
        })
    }

    /// Places with a music type of their own, and whether exteriors without one play the
    /// default type.
    pub fn type_count(&self) -> (usize, bool) {
        (self.types.len(), self.default_type.is_some())
    }

    /// A script's PlayMusic: music type `id` plays beside the place's music, at
    /// 10^(-|ANAM| / 20), looping when ANAM is positive, coming in at once; it replaces
    /// the script music playing; a type without a file (`1NoMusic`) stops it [NVForever
    /// audio.md §13.2 item 7, hypotheses there]. A line for the log.
    pub fn play_script(&mut self, id: u32, spawn: &dyn Fn(Box<dyn FnOnce() + Send>)) -> String {
        if let Some(old) = self.script_playing.lock().unwrap_or_else(|p| p.into_inner()).take() {
            if let Some(mut m) = try_mixer(&self.mixer) {
                m.stop(old);
            }
        }
        let Some((db, files)) = self.scripts.get(&id).cloned() else { return format!("music type {id:08X} not cooked") };
        // Without markers the place's music is a music type too, which the script's
        // replaces (GECK wiki PlayMusic: keeping a marker's music is "NV Only"); it comes
        // back after the script's piece and a pause [hypothesis].
        if self.markers.is_empty() {
            if let Some(p) = self.piece.take() {
                self.pieces_out.push(p);
            }
            self.type_wait = self.type_wait.max(TYPE_PAUSE.0);
        }
        if files.is_empty() {
            return format!("music type {id:08X}: no file, the script's music stops");
        }
        let k = self.random(files.len());
        let path = self.dir.join("music").join(&files[k]);
        let (gain, looping) = (10f32.powf(-db.abs() / 20.0) * MUSIC_GAIN, db > 0.0);
        let (mixer, playing) = (self.mixer.clone(), self.script_playing.clone());
        spawn(Box::new(move || {
            let Ok(bytes) = std::fs::read(&path) else { return };
            let Ok(prep) = nvv_audio::Mixer::prepare_stream(bytes.into(), "mp3", 0.0) else { return };
            let mid = mixer.lock().unwrap_or_else(|p| p.into_inner()).add_prepared(prep, gain, looping, nvv_audio::Volume::Music);
            *playing.lock().unwrap_or_else(|p| p.into_inner()) = Some(mid);
        }));
        format!("music type {id:08X} plays ({}, {:.1} dB)", if looping { "looping" } else { "once" }, -db.abs())
    }

    /// Music types cooked for scripts.
    pub fn script_count(&self) -> usize {
        self.scripts.len()
    }

    pub fn marker_count(&self) -> usize {
        self.markers.len()
    }

    pub fn battle_set_count(&self) -> usize {
        self.battle_sets.len()
    }

    /// Whether battle music is playing (and not ending).
    pub fn in_battle(&self) -> bool {
        self.battle.as_ref().is_some_and(|b| !b.over)
    }

    /// The place's music level now (0 under a battle).
    pub fn place_level(&self) -> f32 {
        self.duck
    }

    /// Plays one of `takes` (relative to the cooked folder) once, read on a worker.
    fn stinger(&mut self, takes: &[String], spawn: &dyn Fn(Box<dyn FnOnce() + Send>)) {
        if takes.is_empty() {
            return;
        }
        let k = self.random(takes.len());
        let path = self.dir.join(&takes[k]);
        let mixer = self.mixer.clone();
        spawn(Box::new(move || {
            let Ok(bytes) = std::fs::read(&path) else { return };
            let ext = if path.extension().is_some_and(|e| e == "ogg") { "ogg" } else { "wav" };
            // Opened here, started under the lock at once (the lock held while opening made
            // the audio thread late, observed 2026-11-28).
            let Ok(prep) = nvv_audio::Mixer::prepare_stream(bytes.into(), ext, 0.0) else { return };
            mixer.lock().unwrap_or_else(|p| p.into_inner()).add_prepared(prep, STINGER_GAIN * MUSIC_GAIN, false, nvv_audio::Volume::Music);
        }));
    }

    /// Starts or ends the battle music (`fighting` this frame) and moves the levels.
    fn battle_update(&mut self, place: Place, pos: Vec3, fighting: bool, dt: f32, spawn: &dyn Fn(Box<dyn FnOnce() + Send>)) -> Option<String> {
        self.calm = if fighting { 0.0 } else { self.calm + dt };
        let on = self.calm < BATTLE_STOP;
        let mut log = None;
        if on && !self.in_battle() {
            // The marker's controller's battle list, else the desert region's.
            let ctrl = self.marker_at(place, pos).map(|(i, _)| self.markers[i].ctrl);
            let list = ctrl.and_then(|c| self.battle_lists.get(&c)).or_else(|| self.battle_lists.get(&0)).cloned().unwrap_or_default();
            let list: Vec<u32> = list.into_iter().filter(|s| self.battle_sets.contains_key(s)).collect();
            if !list.is_empty() {
                let s = list[self.random(list.len())];
                let (file, want, fade, intro) = {
                    let b = &self.battle_sets[&s];
                    (self.dir.join("music").join(&b.file), 10f32.powf(b.db / 20.0), b.fade, b.intro.clone())
                };
                // A battle still fading out stops; the new one starts.
                if let Some(old) = self.battle.take() {
                    if let Some(id) = *old.id.lock().unwrap_or_else(|e| e.into_inner()) {
                        self.mixer.lock().unwrap_or_else(|p| p.into_inner()).stop(id);
                    }
                }
                self.stinger(&intro, spawn);
                let id: Arc<Mutex<Option<u32>>> = Arc::new(Mutex::new(None));
                let (slot, mixer) = (id.clone(), self.mixer.clone());
                spawn(Box::new(move || {
                    let Ok(bytes) = std::fs::read(&file) else { return };
                    let prep = nvv_audio::Mixer::prepare_stream(bytes.into(), "mp3", 0.0).ok();
                    let got = prep.map(|p| mixer.lock().unwrap_or_else(|e| e.into_inner()).add_prepared(p, 0.0, true, nvv_audio::Volume::Music));
                    *slot.lock().unwrap_or_else(|p| p.into_inner()) = got;
                }));
                self.battle = Some(Battle { set: s, id, now: 0.0, want, rate: want / fade, over: false });
                self.duck_rate = 1.0 / fade;
                log = Some(format!("music: battle begins, set {s:08X}{}", ctrl.map_or(" (desert region)".to_string(), |c| format!(" (controller {c:08X})"))));
            }
        } else if !on && self.in_battle() {
            let set = self.battle.as_ref().map_or(0, |b| b.set);
            let (outro, recovery) = self.battle_sets.get(&set).map_or((Vec::new(), 0.0), |b| (b.outro.clone(), b.recovery));
            if let Some(b) = self.battle.as_mut() {
                b.over = true;
            }
            self.recovering = recovery;
            self.stinger(&outro, spawn);
            log = Some(format!("music: battle over; the place's music back in {recovery:.0} s"));
        }
        // Levels.
        if let Some(b) = self.battle.as_mut() {
            let w = if b.over { 0.0 } else { b.want };
            b.now = if b.now < w { (b.now + b.rate * dt).min(w) } else { (b.now - b.rate * dt).max(w) };
            let id = *b.id.lock().unwrap_or_else(|e| e.into_inner());
            let done = b.over && b.now <= 0.0;
            if done {
                if let Some(id) = id {
                    self.mixer.lock().unwrap_or_else(|p| p.into_inner()).stop(id);
                }
                self.battle = None;
            } else if let (Some(id), Some(mut m)) = (id, try_mixer(&self.mixer)) {
                m.set(id, b.now * MUSIC_GAIN, 0.0);
            }
        }
        if !self.in_battle() {
            self.recovering = (self.recovering - dt).max(0.0);
        }
        let duck_want = if self.in_battle() || self.recovering > 0.0 || self.radio_on { 0.0 } else { 1.0 };
        if self.radio_on && !self.in_battle() {
            self.duck_rate = 1.0 / 3.0; // the radio turns it down over 3 s (radio.md)
        }
        self.duck = if self.duck < duck_want { (self.duck + self.duck_rate * dt).min(duck_want) } else { (self.duck - self.duck_rate * dt).max(duck_want) };
        log
    }

    fn random(&mut self, n: usize) -> usize {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        self.rng as usize % n.max(1)
    }

    /// The marker heard at `pos` and the distance to it.
    fn marker_at(&self, place: Place, pos: Vec3) -> Option<(usize, f32)> {
        let mut best: Option<(usize, f32)> = None;
        for (i, m) in self.markers.iter().enumerate() {
            if m.place != place || m.radius <= 0.0 {
                continue;
            }
            let d = m.pos.distance(pos);
            if d <= m.radius && best.is_none_or(|(b, bd)| d / m.radius < bd / self.markers[b].radius) {
                best = Some((i, d));
            }
        }
        best
    }

    /// One frame: what should play at `pos` in `place` at `hour`, fades. Returns a line for
    /// the log when the music changes.
    /// `fighting`: creatures are after the player this frame (starts or keeps the battle).
    #[allow(clippy::too_many_arguments)]
    pub fn update(&mut self, place: Place, pos: Vec3, hour: f32, fighting: bool, dt: f32, spawn: &dyn Fn(Box<dyn FnOnce() + Send>)) -> Option<String> {
        let mut log = if self.hushed { None } else { self.battle_update(place, pos, fighting, dt, spawn) };
        self.check -= dt;
        self.type_wait = (self.type_wait - dt).max(0.0);
        if self.check <= 0.0 && !self.hushed {
            self.check = CHECK;
            if let Some(l) = self.choose(place, pos, hour, spawn) {
                log = Some(l);
            }
        }
        // Fades.
        let duck = if self.hushed { 0.0 } else { self.duck };
        let mixer = self.mixer.clone();
        let Some(mut m) = try_mixer(&mixer) else { return log };
        self.playing.retain_mut(|p| {
            let Some(ids) = *p.ids.lock().unwrap_or_else(|e| e.into_inner()) else { return true };
            let mut audible = false;
            for k in 0..3 {
                let w = if p.leaving { 0.0 } else { p.want[k] };
                let step = p.rate * dt;
                p.now[k] = if p.now[k] < w { (p.now[k] + step).min(w) } else { (p.now[k] - step).max(w) };
                if let Some(id) = ids[k] {
                    m.set(id, p.now[k] * MUSIC_GAIN * duck, 0.0);
                }
                audible |= p.now[k] > 0.0;
            }
            if p.leaving && !audible {
                for id in ids.into_iter().flatten() {
                    m.stop(id);
                }
                return false;
            }
            true
        });
        // The music type's pieces.
        let step = dt / TYPE_FADE;
        if let Some(p) = self.piece.as_mut() {
            p.now = (p.now + step).min(1.0);
            if let Some(id) = *p.id.lock().unwrap_or_else(|e| e.into_inner()) {
                m.set(id, p.now * p.gain * MUSIC_GAIN * duck, 0.0);
            }
        }
        self.pieces_out.retain_mut(|p| {
            p.now = (p.now - step).max(0.0);
            let id = *p.id.lock().unwrap_or_else(|e| e.into_inner());
            match id {
                Some(id) if p.now <= 0.0 => {
                    m.stop(id);
                    false
                }
                Some(id) => {
                    m.set(id, p.now * p.gain * MUSIC_GAIN * duck, 0.0);
                    true
                }
                // Not started yet: kept until its worker has given the id, to stop it.
                None => Arc::strong_count(&p.id) > 1,
            }
        });
        log
    }

    /// The music type wanted where no marker reaches: the place's own, else (exteriors of
    /// a game without markers) the default.
    fn type_at(&self, place: Place) -> Option<&(f32, Vec<String>)> {
        self.types.get(&place).or_else(|| if matches!(place, Place::Exterior(_)) { self.default_type.as_ref() } else { None })
    }

    /// Starts or ends the place's music type (no marker reaches the player here).
    fn choose_type(&mut self, want: Option<(f32, Vec<String>)>, spawn: &dyn Fn(Box<dyn FnOnce() + Send>)) -> Option<String> {
        let mut log = None;
        // A different type, or none: the piece fades out; a new type starts at once.
        if self.piece.as_ref().is_some_and(|p| want.as_ref().is_none_or(|(_, f)| *f != p.files)) {
            let p = self.piece.take().unwrap();
            self.pieces_out.push(p);
            self.type_wait = 0.0;
            log = Some("music: the music type fades out".to_string());
        }
        let Some((db, files)) = want else { return log };
        // A piece over (its id given and no longer playing, or its worker gone without
        // one: the file did not open): a pause, then another.
        if let Some(p) = &self.piece {
            let id = *p.id.lock().unwrap_or_else(|e| e.into_inner());
            let failed = id.is_none() && Arc::strong_count(&p.id) == 1;
            if failed || id.and_then(|id| try_mixer(&self.mixer).map(|m| !m.is_playing(id))).unwrap_or(false) {
                self.piece = None;
                let (a, b) = TYPE_PAUSE;
                self.type_wait = a + (b - a) * (self.random(1000) as f32 / 1000.0);
                return Some(format!("music: the piece is over; the next in {:.0} s", self.type_wait));
            }
            return log;
        }
        // Not while a script's music plays, nor in the pause.
        let script = *self.script_playing.lock().unwrap_or_else(|e| e.into_inner());
        if self.type_wait > 0.0 || script.is_some_and(|id| try_mixer(&self.mixer).is_none_or(|m| m.is_playing(id))) {
            return log;
        }
        let k = self.random(files.len());
        let path = self.dir.join("music").join(&files[k]);
        let id: Arc<Mutex<Option<u32>>> = Arc::new(Mutex::new(None));
        let (slot, mixer) = (id.clone(), self.mixer.clone());
        spawn(Box::new(move || {
            let Ok(bytes) = std::fs::read(&path) else { return };
            let Ok(prep) = nvv_audio::Mixer::prepare_stream(bytes.into(), "mp3", 0.0) else { return };
            let mid = mixer.lock().unwrap_or_else(|p| p.into_inner()).add_prepared(prep, 0.0, false, nvv_audio::Volume::Music);
            *slot.lock().unwrap_or_else(|p| p.into_inner()) = Some(mid);
        }));
        let gain = 10f32.powf(-db.abs() / 20.0);
        let line = format!("music: the music type plays {} (1 of {}, {:.1} dB)", files[k], files.len(), -db.abs());
        self.piece = Some(TypePiece { files, id, gain, now: 0.0 });
        Some(line)
    }

    fn choose(&mut self, place: Place, pos: Vec3, hour: f32, spawn: &dyn Fn(Box<dyn FnOnce() + Send>)) -> Option<String> {
        let here = self.marker_at(place, pos);
        // The set: kept while in the same marker.
        let set = here.and_then(|(i, _)| {
            if let Some((pi, s)) = self.picked {
                if pi == i {
                    return Some(s);
                }
            }
            let sets = self.ctrls.get(&self.markers[i].ctrl)?.sets.clone();
            if sets.is_empty() {
                return None;
            }
            let s = sets[self.random(sets.len())];
            self.picked = Some((i, s));
            Some(s)
        });
        if here.is_none() {
            self.picked = None;
        }
        let night = here.is_some_and(|(i, _)| self.ctrls.get(&self.markers[i].ctrl).is_some_and(|c| !c.is_day(hour)));
        // Where no marker reaches, the place's music type.
        let want_type = if here.is_none() { self.type_at(place).cloned() } else { None };
        let mut log = self.choose_type(want_type, spawn);
        // Leave what no longer fits.
        for p in &mut self.playing {
            if !p.leaving && (Some(p.set) != set || p.night != night || here.map(|h| h.0) != Some(p.marker)) {
                p.leaving = true;
                log = Some("music fades out".to_string());
            }
        }
        let (Some((i, d)), Some(s)) = (here, set) else { return log };
        let Some(st) = self.sets.get(&s) else { return log };
        let m = &self.markers[i];
        let base = if night { 3 } else { 0 };
        let mut percent = [0.0f32; 3];
        let mut want = [0.0f32; 3];
        for k in 0..3 {
            if let Some((_, db, b)) = &st.stems[base + k] {
                percent[k] = *b;
                want[k] = 10f32.powf(db / 20.0);
            }
        }
        if !m.use_ctrl {
            percent[1] = (1.0 - m.layer2) * 100.0;
            percent[2] = (1.0 - m.layer3) * 100.0;
        }
        for k in 0..3 {
            if d > m.radius * percent[k] / 100.0 {
                want[k] = 0.0;
            }
        }
        if let Some(p) = self.playing.iter_mut().find(|p| !p.leaving && p.set == s && p.night == night && p.marker == i) {
            p.want = want;
            return log;
        }
        // Start the set: read its three stems on a worker, start them together.
        let files: Vec<Option<PathBuf>> = (0..3).map(|k| st.stems[base + k].as_ref().map(|(f, ..)| self.dir.join("music").join(f))).collect();
        let ids: Arc<Mutex<Option<[Option<u32>; 3]>>> = Arc::new(Mutex::new(None));
        let (slot, mixer) = (ids.clone(), self.mixer.clone());
        spawn(Box::new(move || {
            let bytes: Vec<Option<Arc<[u8]>>> = files.iter().map(|f| f.as_ref().and_then(|p| std::fs::read(p).ok()).map(Into::into)).collect();
            let mut preps: Vec<Option<nvv_audio::Prepared>> = bytes.iter().map(|b| b.as_ref().and_then(|b| nvv_audio::Mixer::prepare_stream(b.clone(), "mp3", 0.0).ok())).collect();
            let mut m = mixer.lock().unwrap_or_else(|p| p.into_inner());
            let mut out = [None; 3];
            for k in 0..3 {
                if let Some(p) = preps[k].take() {
                    out[k] = Some(m.add_prepared(p, 0.0, true, nvv_audio::Volume::Music));
                }
            }
            *slot.lock().unwrap_or_else(|p| p.into_inner()) = Some(out);
        }));
        self.playing.push(Playing { marker: i, set: s, night, ids, want, now: [0.0; 3], rate: 1.0 / st.crossfade.max(0.5), leaving: false });
        Some(format!("music: marker {i} (radius {:.0}, {:.0} away), set {s:08X} {}, layers {:?}", m.radius, d, if night { "night" } else { "day" }, want.map(|w| w > 0.0)))
    }
}
