//! A robot player for tests on the PC (`NVV_BENCH=1 NVV_TOUR=<part>/<parts>`, `NVV_FPS=0`): stands
//! where the player arrives at every door, faces it, and notes what CROSS would use instead, and
//! visits every map marker. `NVV_TOUR=quests` sets every stage of every quest. Findings are the
//! log's `TOUR` lines; `NVV_TOUR_FROM=<n>` goes on from stop n after a crash.

use super::*;

struct Stop {
    at: Place,
    pos: Vec3,
    door: Option<usize>,
    name: String,
}

#[derive(Default)]
pub struct Tour {
    stops: Vec<Stop>,
    n: usize,
    frames: u32,
    since: Option<std::time::Instant>,
    quests: Vec<u32>,
}

thread_local! { static TOUR: std::cell::RefCell<Tour> = Default::default(); }

fn key(p: Place) -> (u8, u32) {
    match p {
        Place::Interior(c) => (0, c),
        Place::Exterior(w) => (1, w),
    }
}

impl World {
    pub(super) fn tour_frame(&mut self) {
        self.controls_off = Default::default();
        (self.opening_cam, self.opening_wait, self.seated, self.live, self.gai) = (None, None, None, None, None);
        (self.combat.dead_for, self.combat.health) = (None, self.combat.max_health);
        if let Some((m, _)) = self.nv_menu.take() {
            let _ = self.game.answer_script_menu(m.code, 0);
        }
        TOUR.with(|t| {
            let t = &mut *t.borrow_mut();
            if t.stops.is_empty() && t.quests.is_empty() {
                self.tour_plan(t);
            }
            if t.quests.is_empty() { self.tour_stop(t) } else { self.tour_quest(t) }
        });
    }

    fn tour_plan(&mut self, t: &mut Tour) {
        let what = std::env::var("NVV_TOUR").unwrap_or_default();
        t.n = std::env::var("NVV_TOUR_FROM").ok().and_then(|n| n.parse().ok()).unwrap_or(0);
        if what == "quests" {
            t.quests = self.game.game_mut().map_or(Vec::new(), |g| g.data.quests.keys().map(|q| q.0).collect());
            crate::info!("TOUR {} quests", t.quests.len());
            return;
        }
        let (part, parts) = what.split_once('/').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?))).unwrap_or((0usize, 1usize));
        let doors = self.interiors.as_ref().map_or(Vec::new(), |d| d.doors.clone());
        let mut stops = Vec::new();
        for (i, d) in doors.iter().enumerate() {
            let here = Vec3::from(d.pos);
            let back = doors.iter().filter(|p| p.to == d.at).map(|p| Vec3::from(p.dest_pos)).min_by(|a, b| a.distance(here).total_cmp(&b.distance(here)));
            match back.filter(|b| b.distance(here) < 400.0) {
                Some(pos) => stops.push(Stop { at: d.at, pos, door: Some(i), name: format!("{:08X} {} -> {}", d.form_id, self.place_name(d.at), self.place_name(d.to)) }),
                None => crate::info!("TOUR oneway {:08X} {} -> {}", d.form_id, self.place_name(d.at), self.place_name(d.to)),
            }
        }
        for (name, pos) in load_markers() {
            stops.push(Stop { at: Place::Exterior(WASTELAND_NV), pos, door: None, name });
        }
        stops.sort_by_key(|s| (key(s.at), (s.pos.x / 8192.0) as i32, (s.pos.y / 8192.0) as i32));
        if let Ok(only) = std::env::var("NVV_TOUR_ONLY") {
            stops.retain(|s| only.split(',').any(|o| s.name.starts_with(o)));
        }
        let each = stops.len().div_ceil(parts);
        t.stops = stops.into_iter().skip(part * each).take(each).collect();
        crate::info!("TOUR {} stops", t.stops.len());
    }

    fn tour_stop(&mut self, t: &mut Tour) {
        let Some(s) = t.stops.get(t.n) else {
            crate::info!("TOUR done");
            crate::log::shutdown();
            unsafe { sys::sceKernelExitProcess(0) };
            return;
        };
        if t.frames == 0 {
            crate::info!("TOUR {} at {}", t.n, s.name);
            self.enter(s.at, s.pos, 0.0);
            t.since = Some(std::time::Instant::now());
        }
        let Some(d) = s.door.and_then(|i| self.interiors.as_ref()?.doors.get(i)).cloned() else {
            t.frames += 1;
            if t.since.is_some_and(|x| x.elapsed().as_millis() > 1500) {
                self.tour_fell(s);
                (t.n, t.frames) = (t.n + 1, 0);
            }
            return;
        };
        let v = Vec3::from(d.pos) + Vec3::Z * 70.0 - self.eye;
        self.yaw = v.y.atan2(v.x);
        self.pitch = v.z.atan2(v.truncate().length());
        t.frames += 1;
        let loaded = self.inside.as_ref().is_none_or(|i| i.3);
        let long = t.since.map_or(0, |x| x.elapsed().as_millis());
        if !(loaded && t.frames > 12 && long > if matches!(s.at, Place::Interior(_)) { 250 } else { 900 }) && long < 8000 {
            return;
        }
        if !loaded {
            crate::info!("TOUR NOLOAD {}", s.name);
        } else if self.game.ref_enabled(d.form_id) {
            self.tour_fell(s);
            let own = self.activators.iter().position(|a| a.0 == d.form_id);
            let mut first = Vec::new();
            if let Some(k) = self.activator.filter(|k| Some(*k) != own) { first.push(format!("use {} {:08X}", self.activators[k].3, self.activators[k].0)) }
            if let Some(k) = self.seat { first.push(format!("sit {}", self.seats[k].5)) }
            if let Some(k) = self.terminal { first.push(format!("terminal {}", self.terminals[k].3)) }
            if self.chest.is_some() { first.push("container".into()) }
            if self.corpse.is_some() { first.push("body".into()) }
            if self.npc.is_some() { first.push("person".into()) }
            if self.item.is_some() { first.push("item".into()) }
            if !first.is_empty() {
                let (eye, view) = self.view_ray();
                crate::info!("TOUR BLOCKED {} by {} (eye {:.0} view {:.2} feet {:.0} door {:.0})", s.name, first.join(", "), eye, view, self.body.pos, Vec3::from(d.pos));
            } else if self.door != s.door {
                crate::info!("TOUR NOTREACHED {} at {:.0} units{}", s.name, v.length(), if self.door.is_some() { ", another door instead" } else { "" });
            }
        } else {
            crate::info!("TOUR HIDDEN {}", s.name);
        }
        (t.n, t.frames) = (t.n + 1, 0);
    }

    fn tour_fell(&self, s: &Stop) {
        let fall = s.pos.z + EYE_HEIGHT - self.eye.z;
        if fall > 250.0 {
            crate::info!("TOUR FELL {:.0} at {}", fall, s.name);
        }
    }

    fn tour_quest(&mut self, t: &mut Tour) {
        let Some(&q) = t.quests.get(t.n) else {
            crate::info!("TOUR done");
            crate::log::shutdown();
            unsafe { sys::sceKernelExitProcess(0) };
            return;
        };
        t.n += 1;
        let Some(g) = self.game.game_mut() else { return };
        let q = fnv_sim::FormId(q);
        let Some(def) = g.data.quests.get(&q) else { return };
        crate::info!("TOUR {} quest {q} {}", t.n - 1, g.data.name(q));
        for stage in def.stages.keys().copied().collect::<Vec<_>>() {
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| g.set_stage(q, stage))).is_err() {
                crate::info!("TOUR CRASH quest {q} stage {stage}");
            }
        }
    }
}
