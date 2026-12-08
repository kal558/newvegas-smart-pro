//! Ambient sound: what plays by itself around the player (`sound/ambient.txt`, cooked by
//! `nvv-music`). Three layers, each a handful of looping voices on the mixer:
//!
//! - placed looping sound references (REFR whose base is a SOUN with the Loop flag): the
//!   nearest few that reach the player, with distance falloff ([`nvv_audio::spatial`]);
//! - an interior's acoustic space (CELL XCAS -> ASPC), a room tone by time of day;
//! - the weather's loops (WTHR SNAM: wind, rain), outdoors.
//!
//! Exteriors also get their region's sounds (REGN RDSD): a one-shot now and then, picked by
//! the sounds' chances [hypothesis: the chance is per roll, one roll every [`REGION_EVERY`]
//! seconds; the weather bits are honoured when the weather is told].
//!
//! The game thread only decides which voices should sound (4 times a second, the places'
//! lists are short) and sets their levels; files are decoded and started on a worker
//! (`spawn`), and the mixer is only ever tried, never waited for.

use glam::Vec3;
use nvv_audio::{Mixer, Shared, Sound, Volume};
use nvv_cooked::interiors::Place;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};

/// Level of the ambient layers [hypothesis: to taste, under the music].
const GAIN: f32 = 0.5;
/// The most placed sounds heard at once.
const MAX_REFS: usize = 5;
/// Seconds between decisions of which voices sound.
const CHECK: f32 = 0.25;
/// Seconds between rolls of the region's sounds.
const REGION_EVERY: f32 = 12.0;
/// Decoded files kept when none plays (memory on the handhelds).
const KEEP: usize = 6;

type Spawn<'a> = &'a dyn Fn(Box<dyn FnOnce() + Send>);

struct Snd {
    min: f32,
    max: f32,
    files: Vec<String>,
}

/// A voice's state shared with the worker that starts it.
struct Shared1 {
    id: Mutex<Option<u32>>,
    /// Dropped before it started: the worker must not start it.
    cancel: AtomicBool,
    level: Mutex<(f32, f32)>,
}

struct Voice {
    shared: Arc<Shared1>,
    file: String,
    wanted: bool,
}

pub struct Ambient {
    mixer: Shared,
    dir: PathBuf,
    sounds: HashMap<u32, Snd>,
    refs: HashMap<Place, Vec<(u32, Vec3)>>,
    rooms: HashMap<u32, [u32; 4]>,
    weathers: HashMap<u32, Vec<u32>>,
    /// Region sounds: (SOUN, weather bits, chance %).
    region_sounds: HashMap<u32, Vec<(u32, u8, f32)>>,
    /// Region areas: (region, world, polygon).
    areas: Vec<(u32, u32, Vec<[f32; 2]>)>,
    cache: Arc<Mutex<HashMap<String, Option<Arc<Sound>>>>>,
    voices: HashMap<u64, Voice>,
    check: f32,
    region_wait: f32,
    rng: u32,
}

fn try_mixer(m: &Shared) -> Option<MutexGuard<'_, Mixer>> {
    match m.try_lock() {
        Ok(g) => Some(g),
        Err(TryLockError::Poisoned(p)) => Some(p.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    }
}

fn place_of(s: &str) -> Option<Place> {
    let v = u32::from_str_radix(s.get(1..)?, 16).ok()?;
    match s.as_bytes().first()? {
        b'W' => Some(Place::Exterior(v)),
        b'I' => Some(Place::Interior(v)),
        _ => None,
    }
}

fn inside(pts: &[[f32; 2]], x: f32, y: f32) -> bool {
    let mut c = false;
    let mut j = pts.len().saturating_sub(1);
    for i in 0..pts.len() {
        let (a, b) = (pts[i], pts[j]);
        if (a[1] > y) != (b[1] > y) && x < (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1]) + a[0] {
            c = !c;
        }
        j = i;
    }
    c
}

/// The time of day's loop of an acoustic space: dawn 5-9, afternoon 9-17, dusk 17-21, night
/// (the first when a time has none), as NVForever's `AcousticSpace::loop_at`.
fn loop_at(l: &[u32; 4], hour: f32) -> u32 {
    let k = match hour {
        h if (5.0..9.0).contains(&h) => 0,
        h if (9.0..17.0).contains(&h) => 1,
        h if (17.0..21.0).contains(&h) => 2,
        _ => 3,
    };
    if l[k] != 0 { l[k] } else { l[0] }
}

impl Ambient {
    /// Reads `sound/ambient.txt` under the cooked folder; None without it.
    pub fn load(dir: &Path, mixer: Shared) -> Option<Ambient> {
        let text = std::fs::read_to_string(dir.join("sound").join("ambient.txt")).ok()?;
        let hex = |s: &str| u32::from_str_radix(s, 16).ok();
        let num = |s: Option<&&str>| s.and_then(|v| v.parse::<f32>().ok());
        let mut a = Ambient { mixer, dir: dir.to_path_buf(), sounds: HashMap::new(), refs: HashMap::new(), rooms: HashMap::new(), weathers: HashMap::new(), region_sounds: HashMap::new(), areas: Vec::new(), cache: Default::default(), voices: HashMap::new(), check: 0.0, region_wait: REGION_EVERY * 0.5, rng: 0x9E37_79B9 };
        for l in text.lines() {
            let f: Vec<&str> = l.split(' ').collect();
            match f.first().copied() {
                Some("soun") if f.len() >= 6 => {
                    if let (Some(id), Some(min), Some(max)) = (hex(f[1]), num(f.get(2)), num(f.get(3))) {
                        a.sounds.insert(id, Snd { min, max, files: f[5].split(',').map(|s| format!("sound/{s}")).collect() });
                    }
                }
                Some("ref") if f.len() >= 6 => {
                    if let (Some(p), Some(id), Some(x), Some(y), Some(z)) = (place_of(f[1]), hex(f[2]), num(f.get(3)), num(f.get(4)), num(f.get(5))) {
                        a.refs.entry(p).or_default().push((id, Vec3::new(x, y, z)));
                    }
                }
                Some("room") if f.len() >= 6 => {
                    if let Some(c) = hex(&f[1][1..]) {
                        let mut l = [0u32; 4];
                        for k in 0..4 {
                            l[k] = hex(f[2 + k]).unwrap_or(0);
                        }
                        a.rooms.insert(c, l);
                    }
                }
                Some("wthr") if f.len() >= 3 => {
                    if let Some(w) = hex(f[1]) {
                        a.weathers.insert(w, f[2].split(',').filter_map(hex).collect());
                    }
                }
                Some("rsnd") if f.len() >= 5 => {
                    if let (Some(r), Some(s), Ok(w), Some(c)) = (hex(f[1]), hex(f[2]), f[3].parse::<u8>(), num(f.get(4))) {
                        a.region_sounds.entry(r).or_default().push((s, w, c));
                    }
                }
                Some("rarea") if f.len() >= 9 => {
                    if let (Some(r), Some(Place::Exterior(w))) = (hex(f[1]), place_of(f[2])) {
                        let v: Vec<f32> = f[3..].iter().filter_map(|s| s.parse().ok()).collect();
                        a.areas.push((r, w, v.chunks_exact(2).map(|c| [c[0], c[1]]).collect()));
                    }
                }
                _ => {}
            }
        }
        Some(a)
    }

    /// (placed loops, rooms, region sounds) cooked.
    pub fn counts(&self) -> (usize, usize, usize) {
        (self.refs.values().map(|v| v.len()).sum(), self.rooms.len(), self.region_sounds.len())
    }

    /// (voices wanted, voices started) now, for the log.
    pub fn voice_counts(&self) -> (usize, usize) {
        (self.voices.len(), self.voices.values().filter(|v| v.shared.id.lock().unwrap_or_else(|e| e.into_inner()).is_some()).count())
    }

    fn random(&mut self) -> u32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        self.rng
    }

    /// Voices that should sound now: key, file, gain, pan.
    fn wanted(&self, place: Place, pos: Vec3, forward: Vec3, hour: f32, weather: Option<u32>) -> Vec<(u64, String, f32, f32)> {
        let mut out = Vec::new();
        let mut near: Vec<(f32, u32, usize, Vec3)> = Vec::new();
        for (i, (id, at)) in self.refs.get(&place).into_iter().flatten().enumerate() {
            let Some(s) = self.sounds.get(id) else { continue };
            let d = at.distance(pos);
            if s.max > 0.0 && d < s.max {
                near.push((d, *id, i, *at));
            }
        }
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, id, i, at) in near.into_iter().take(MAX_REFS) {
            let s = &self.sounds[&id];
            let (g, pan) = nvv_audio::spatial(pos, forward, at, s.min, s.max.max(s.min + 1.0));
            out.push((((i as u64) << 32) | id as u64, s.files[0].clone(), g * GAIN, pan));
        }
        match place {
            Place::Interior(cell) => {
                if let Some(s) = self.rooms.get(&cell).map(|l| loop_at(l, hour)).and_then(|id| self.sounds.get(&id).map(|s| (id, s))) {
                    out.push((u64::MAX - s.0 as u64, s.1.files[0].clone(), GAIN, 0.0));
                }
            }
            Place::Exterior(_) => {
                for id in weather.and_then(|w| self.weathers.get(&w)).into_iter().flatten() {
                    if let Some(s) = self.sounds.get(id) {
                        out.push((u64::MAX / 2 + *id as u64, s.files[0].clone(), GAIN, 0.0));
                    }
                }
            }
        }
        out
    }

    /// Called every frame: place, the ear's position and facing, the hour of the day, the
    /// weather's FormID outdoors, seconds passed. `spawn` runs the decoding.
    pub fn update(&mut self, place: Place, pos: Vec3, forward: Vec3, hour: f32, weather: Option<u32>, dt: f32, spawn: Spawn) {
        self.check -= dt;
        if self.check > 0.0 {
            return;
        }
        self.check = CHECK;
        let want = self.wanted(place, pos, forward, hour, weather);
        for v in self.voices.values_mut() {
            v.wanted = false;
        }
        for (key, file, gain, pan) in want {
            match self.voices.get_mut(&key) {
                Some(v) => {
                    v.wanted = true;
                    *v.shared.level.lock().unwrap_or_else(|e| e.into_inner()) = (gain, pan);
                }
                None => {
                    let shared = Arc::new(Shared1 { id: Mutex::new(None), cancel: AtomicBool::new(false), level: Mutex::new((gain, pan)) });
                    self.start(file.clone(), shared.clone(), spawn);
                    self.voices.insert(key, Voice { shared, file, wanted: true });
                }
            }
        }
        // Levels, and the voices no longer wanted stop (kept until the mixer is free).
        if let Some(mut m) = try_mixer(&self.mixer) {
            self.voices.retain(|_, v| {
                let id = *v.shared.id.lock().unwrap_or_else(|e| e.into_inner());
                if v.wanted {
                    if let Some(id) = id {
                        let (g, p) = *v.shared.level.lock().unwrap_or_else(|e| e.into_inner());
                        m.set(id, g, p);
                    }
                    return true;
                }
                v.shared.cancel.store(true, Ordering::Relaxed);
                if let Some(id) = id {
                    m.stop(id);
                }
                false
            });
        }
        self.prune();
        // Region sounds outdoors.
        if let Place::Exterior(world) = place {
            self.region_wait -= CHECK;
            if self.region_wait <= 0.0 {
                self.region_wait = REGION_EVERY * (0.5 + (self.random() % 100) as f32 / 100.0);
                self.region_roll(world, pos, spawn);
            }
        }
    }

    fn prune(&mut self) {
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        if cache.len() > KEEP {
            let used: Vec<&str> = self.voices.values().map(|v| v.file.as_str()).collect();
            cache.retain(|k, _| used.contains(&k.as_str()));
        }
    }

    /// One roll of the sounds of the regions around `pos`.
    fn region_roll(&mut self, world: u32, pos: Vec3, spawn: Spawn) {
        let regions: Vec<u32> = self.areas.iter().filter(|(r, w, p)| *w == world && self.region_sounds.contains_key(r) && inside(p, pos.x, pos.y)).map(|a| a.0).collect();
        // The roll is over the sum of the chances (a region with a lot of sounds listed their
        // chances sum over 100: a roll of 0-99 only ever reached the first few, never the wind).
        for r in regions {
            let total: f32 = self.region_sounds[&r].iter().map(|s| s.2).sum();
            let pick = self.random() % (total.max(100.0) as u32);
            let mut at = 0.0;
            for &(id, _weathers, chance) in &self.region_sounds[&r] {
                at += chance;
                if (pick as f32) < at {
                    if let Some(f) = self.sounds.get(&id).and_then(|s| s.files.first()).cloned() {
                        let shared = Arc::new(Shared1 { id: Mutex::new(None), cancel: AtomicBool::new(false), level: Mutex::new((GAIN * 0.8, 0.0)) });
                        self.start_with(f, shared, false, spawn);
                    }
                    return;
                }
            }
        }
    }

    fn start(&self, file: String, shared: Arc<Shared1>, spawn: Spawn) {
        self.start_with(file, shared, true, spawn);
    }

    /// Decodes `file` on a worker (once: the cache) and starts it there.
    fn start_with(&self, file: String, shared: Arc<Shared1>, looping: bool, spawn: Spawn) {
        let (dir, cache, mixer) = (self.dir.clone(), self.cache.clone(), self.mixer.clone());
        spawn(Box::new(move || {
            let have = cache.lock().unwrap_or_else(|e| e.into_inner()).get(&file).cloned();
            let sound = match have {
                Some(s) => s,
                None => {
                    let ext = file.rsplit('.').next().unwrap_or("wav").to_string();
                    let s = std::fs::read(dir.join(&file)).ok().and_then(|b| nvv_audio::decode(b, &ext).ok()).map(Arc::new);
                    cache.lock().unwrap_or_else(|e| e.into_inner()).insert(file.clone(), s.clone());
                    s
                }
            };
            let Some(sound) = sound else { return };
            if shared.cancel.load(Ordering::Relaxed) {
                return;
            }
            let (g, p) = *shared.level.lock().unwrap_or_else(|e| e.into_inner());
            let id = mixer.lock().unwrap_or_else(|e| e.into_inner()).play_on(sound, g, p, looping, Volume::Effects);
            // Stopped while it started: stop it here.
            if shared.cancel.load(Ordering::Relaxed) && looping {
                mixer.lock().unwrap_or_else(|e| e.into_inner()).stop(id);
            } else {
                *shared.id.lock().unwrap_or_else(|e| e.into_inner()) = Some(id);
            }
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs a cooked folder with `sound/ambient.txt` (`AMBIENT_DIR`): stands in an interior
    /// and in the open and mixes what the ambient layer plays (workers run inline).
    #[test]
    fn plays_in_interior_and_exterior() {
        let Ok(dir) = std::env::var("AMBIENT_DIR") else { return };
        let mixer = Mixer::shared();
        let mut a = Ambient::load(Path::new(&dir), mixer.clone()).expect("ambient.txt");
        let inline: &dyn Fn(Box<dyn FnOnce() + Send>) = &|j| j();
        for (place, pos) in [(Place::Interior(0x0010_5619), Vec3::new(640.0, -196.0, 2380.0)), (Place::Exterior(0x000D_A726), Vec3::new(-68949.0, 3794.0, 8623.0))] {
            for _ in 0..4 {
                a.update(place, pos, Vec3::X, 10.0, None, 0.3, inline);
            }
            let mut out = vec![0i16; 48000 * 2];
            mixer.lock().unwrap().mix(&mut out);
            let rms = (out.iter().map(|&s| (s as f64).powi(2)).sum::<f64>() / out.len() as f64).sqrt();
            println!("{place:?}: {} voices, rms {rms:.0}", a.voices.len());
            assert!(rms > 10.0, "{place:?} is silent");
        }
    }
}
