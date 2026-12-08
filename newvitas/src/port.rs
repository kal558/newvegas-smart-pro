//! What the PS Vita's system and vitaGL calls (`sys.rs`) do on a Linux handheld (made for the
//! TrimUI Smart Pro under Knulli) and, for testing, on a Windows PC: the same names and
//! signatures, over SDL2 loaded at run time.
//!
//! The game draws at 960x544 as on the Vita, into a framebuffer of its own that `vglSwapBuffers`
//! scales to the window (bars where its shape differs). `NVV_SCALE` (0.4 to 1) draws it at fewer pixels: the framebuffer
//! and every viewport on it shrink, the game does not notice.
//!
//! Settings from the environment: NVV_SCALE, NVV_VSYNC (swap interval), NVV_SDL (SDL2 library),
//! NVV_WINDOW=1 (a window instead of the full screen), NVV_SWAP_AB=1, NVV_SHOT=<file> with
//! NVV_SHOT_AT=<frame> (a picture of that frame, as PPM), NVV_KEYS (see `script`).
#![allow(non_snake_case, clippy::missing_safety_doc)]

use crate::sys::*;
use core::ffi::{c_char, c_int, c_uint, c_void};
use std::cell::Cell;
use std::ffi::{CStr, CString};
use std::sync::atomic::{AtomicI32, AtomicU32, AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

// ---------------------------------------------------------------- library loading

#[cfg(unix)]
mod dl {
    use core::ffi::{c_char, c_int, c_void};
    #[link(name = "dl")]
    extern "C" {
        pub fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
        pub fn dlsym(lib: *mut c_void, name: *const c_char) -> *mut c_void;
    }
    pub unsafe fn open(n: *const c_char) -> *mut c_void {
        dlopen(n, 0x102) // RTLD_NOW | RTLD_GLOBAL
    }
    pub const NAMES: [&str; 3] = ["libSDL2-2.0.so.0", "libSDL2-2.0.so", "libSDL2.so"];
}
#[cfg(windows)]
mod dl {
    use core::ffi::{c_char, c_void};
    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryA(name: *const c_char) -> *mut c_void;
        fn GetProcAddress(lib: *mut c_void, name: *const c_char) -> *mut c_void;
    }
    pub unsafe fn open(n: *const c_char) -> *mut c_void {
        LoadLibraryA(n)
    }
    pub unsafe fn dlsym(lib: *mut c_void, n: *const c_char) -> *mut c_void {
        GetProcAddress(lib, n)
    }
    pub const NAMES: [&str; 1] = ["SDL2.dll"];
}

macro_rules! sdl {
    ($($f:ident($($a:ty),*) $(-> $r:ty)?;)*) => {
        struct Sdl { $($f: unsafe extern "C" fn($($a),*) $(-> $r)?,)* }
        unsafe fn load_sdl() -> Sdl {
            let named = std::env::var("NVV_SDL").ok();
            let lib = named.iter().map(|s| s.as_str()).chain(dl::NAMES).map(|n| {
                let n = CString::new(n).unwrap();
                dl::open(n.as_ptr())
            }).find(|l| !l.is_null()).unwrap_or_else(|| fatal("SDL2 not found"));
            Sdl { $($f: {
                let p = dl::dlsym(lib, concat!(stringify!($f), "\0").as_ptr().cast());
                if p.is_null() { fatal(concat!("SDL2 lacks ", stringify!($f))) }
                core::mem::transmute::<*mut c_void, unsafe extern "C" fn($($a),*) $(-> $r)?>(p)
            },)* }
        }
    };
}

type P = *mut c_void;
sdl! {
    SDL_Init(u32) -> c_int;
    SDL_Quit();
    SDL_SetHint(*const c_char, *const c_char) -> c_int;
    SDL_GetError() -> *const c_char;
    SDL_GL_SetAttribute(c_int, c_int) -> c_int;
    SDL_CreateWindow(*const c_char, c_int, c_int, c_int, c_int, u32) -> P;
    SDL_GL_CreateContext(P) -> P;
    SDL_GL_GetProcAddress(*const c_char) -> P;
    SDL_GL_SetSwapInterval(c_int) -> c_int;
    SDL_GL_SwapWindow(P);
    SDL_GL_GetDrawableSize(P, *mut c_int, *mut c_int);
    SDL_ShowCursor(c_int) -> c_int;
    SDL_PollEvent(*mut [u64; 16]) -> c_int;
    SDL_GetKeyboardState(*mut c_int) -> *const u8;
    SDL_NumJoysticks() -> c_int;
    SDL_IsGameController(c_int) -> c_int;
    SDL_GameControllerOpen(c_int) -> P;
    SDL_GameControllerMapping(P) -> *const c_char;
    SDL_GameControllerGetButton(P, c_int) -> u8;
    SDL_GameControllerGetAxis(P, c_int) -> i16;
    SDL_OpenAudioDevice(*const c_char, c_int, *const AudioSpec, *mut AudioSpec, c_int) -> u32;
    SDL_PauseAudioDevice(u32, c_int);
    SDL_QueueAudio(u32, *const c_void, u32) -> c_int;
    SDL_GetQueuedAudioSize(u32) -> u32;
}

#[repr(C)]
struct AudioSpec {
    freq: c_int,
    format: u16,
    channels: u8,
    silence: u8,
    samples: u16,
    padding: u16,
    size: u32,
    callback: P,
    userdata: P,
}

fn fatal(why: &str) -> ! {
    crate::error!("{why}");
    eprintln!("{why}");
    std::process::exit(1)
}

fn sdl() -> &'static Sdl {
    static S: OnceLock<Sdl> = OnceLock::new();
    S.get_or_init(|| unsafe { load_sdl() })
}

fn sdl_error() -> String {
    unsafe { CStr::from_ptr((sdl().SDL_GetError)()) }.to_string_lossy().into_owned()
}

/// `settings.txt` beside the program: NAME=value lines, where the environment does not set them.
pub fn read_settings() {
    for l in std::fs::read_to_string("settings.txt").unwrap_or_default().lines() {
        if let Some((k, v)) = l.split_once('=').map(|(k, v)| (k.trim(), v.trim())) {
            if k.starts_with("NVV_") && std::env::var_os(k).is_none() {
                std::env::set_var(k, v);
            }
        }
    }
}

/// Where the 16:9 picture goes on a `w` by `h` screen: x0, y0, x1, y1, with bars unless it
/// very nearly fits.
fn fit(w: i32, h: i32) -> [i32; 4] {
    let (a, b) = (w * 9, h * 16);
    if (a - b).abs() * 30 < b {
        return [0, 0, w, h];
    }
    let (pw, ph) = if a > b { (h * 16 / 9, h) } else { (w, w * 9 / 16) };
    let (x, y) = ((w - pw) / 2, (h - ph) / 2);
    [x, y, x + pw, y + ph]
}

/// The render scale that draws as many pixels as the letterboxed picture on a w x h screen,
/// at most 1 (960x544) and in steps of 1/16 so the sizes stay even.
fn auto_scale(w: i32, h: i32) -> f32 {
    let [x0, _, x1, _] = fit(w, h);
    if w <= 0 || h <= 0 {
        return 1.0;
    }
    ((x1 - x0) as f32 / W as f32 * 16.0).ceil().min(16.0) / 16.0
}

fn env_num(name: &str) -> Option<f32> {
    std::env::var(name).ok()?.trim().parse().ok()
}

// ---------------------------------------------------------------- graphics

pub const W: i32 = 960;
pub const H: i32 = 544;

type GlFn = unsafe extern "system" fn();
macro_rules! gl {
    ($($f:ident($($a:ty),*) $(-> $r:ty)?;)*) => {
        struct Gl { $($f: unsafe extern "system" fn($($a),*) $(-> $r)?,)* }
        unsafe fn load_gl() -> Gl {
            Gl { $($f: {
                let p = (sdl().SDL_GL_GetProcAddress)(concat!(stringify!($f), "\0").as_ptr().cast());
                if p.is_null() { fatal(concat!("the driver lacks ", stringify!($f))) }
                core::mem::transmute::<P, unsafe extern "system" fn($($a),*) $(-> $r)?>(p)
            },)* }
        }
    };
}
gl! {
    glGenFramebuffers(c_int, *mut u32);
    glBindFramebuffer(u32, u32);
    glGenRenderbuffers(c_int, *mut u32);
    glBindRenderbuffer(u32, u32);
    glRenderbufferStorage(u32, u32, c_int, c_int);
    glFramebufferRenderbuffer(u32, u32, u32, u32);
    glCheckFramebufferStatus(u32) -> u32;
    glBlitFramebuffer(c_int, c_int, c_int, c_int, c_int, c_int, c_int, c_int, u32, u32);
    glInvalidateFramebuffer(u32, c_int, *const u32);
    glViewport(c_int, c_int, c_int, c_int);
    glGetIntegerv(u32, *mut c_int);
    glGetString(u32) -> *const c_char;
    glClearColor(f32, f32, f32, f32);
    glClear(u32);
    glClearBufferfv(u32, c_int, *const f32);
    glReadPixels(c_int, c_int, c_int, c_int, u32, u32, P);
    glGetError() -> u32;
}

const FRAMEBUFFER: u32 = 0x8D40;
const READ_FRAMEBUFFER: u32 = 0x8CA8;
const DRAW_FRAMEBUFFER: u32 = 0x8CA9;
const RENDERBUFFER: u32 = 0x8D41;
const COLOR0: u32 = 0x8CE0;
const DEPTH: u32 = 0x8D00;

struct Screen {
    gl: Gl,
    window: usize,
    fbo: u32,
    w: i32,
    h: i32,
    out: (i32, i32),
}
static SCREEN: OnceLock<Screen> = OnceLock::new();
/// The framebuffer bound and the viewport asked for (the game's own 960x544 terms), so the
/// game can read its viewport back and set it again without scaling it twice.
static BOUND: AtomicU32 = AtomicU32::new(0);
static VIEW: [AtomicI32; 4] = [AtomicI32::new(0), AtomicI32::new(0), AtomicI32::new(W), AtomicI32::new(H)];

fn screen() -> &'static Screen {
    SCREEN.get().unwrap_or_else(|| fatal("graphics used before they were started"))
}

unsafe extern "system" fn bind_framebuffer(target: u32, id: u32) {
    let s = screen();
    let id = if id == 0 { s.fbo } else { id };
    BOUND.store(id, Ordering::Relaxed);
    (s.gl.glBindFramebuffer)(target, id);
}

unsafe extern "system" fn viewport(x: c_int, y: c_int, w: c_int, h: c_int) {
    let s = screen();
    for (v, n) in VIEW.iter().zip([x, y, w, h]) {
        v.store(n, Ordering::Relaxed);
    }
    if BOUND.load(Ordering::Relaxed) == s.fbo && s.w != W {
        (s.gl.glViewport)(x * s.w / W, y * s.h / H, w * s.w / W, h * s.h / H);
    } else {
        (s.gl.glViewport)(x, y, w, h);
    }
}

unsafe extern "system" fn get_integerv(name: u32, out: *mut c_int) {
    if name == 0x0BA2 {
        for (i, v) in VIEW.iter().enumerate() {
            *out.add(i) = v.load(Ordering::Relaxed);
        }
        return;
    }
    (screen().gl.glGetIntegerv)(name, out);
}

pub unsafe fn vglGetProcAddress(name: *const c_char) -> *mut c_void {
    match CStr::from_ptr(name).to_bytes() {
        b"glBindFramebuffer" => bind_framebuffer as unsafe extern "system" fn(u32, u32) as P,
        b"glViewport" => viewport as unsafe extern "system" fn(c_int, c_int, c_int, c_int) as P,
        b"glGetIntegerv" => get_integerv as unsafe extern "system" fn(u32, *mut c_int) as P,
        // Debug output is never asked of a handheld's driver.
        _ => (sdl().SDL_GL_GetProcAddress)(name),
    }
}

pub unsafe fn vglSetupGarbageCollector(_priority: c_int, _affinity: c_int) {}
pub unsafe fn vglSetCircularPoolSize(_size: c_uint) {}
pub unsafe fn vglMemTotal(_ty: c_uint) -> usize {
    128 << 20
}
pub unsafe fn vglMemFree(_ty: c_uint) -> usize {
    64 << 20 // never short: the texture cache keeps to its own budget
}

pub unsafe fn vglInitWithCustomThreshold(
    _legacy: c_int, _w: c_int, _h: c_int, _ram: c_int, _cdram: c_int, _phycont: c_int, _cdlg: c_int, _msaa: c_uint,
) -> u8 {
    let s = sdl();
    // Sound, video, controllers; the B button where the pad says it is, not by its letter.
    (s.SDL_SetHint)(c"SDL_GAMECONTROLLER_USE_BUTTON_LABELS".as_ptr(), c"0".as_ptr());
    (s.SDL_SetHint)(c"SDL_OPENGL_ES_DRIVER".as_ptr(), if cfg!(windows) { c"0".as_ptr() } else { c"1".as_ptr() });
    if (s.SDL_Init)(0x10 | 0x20 | 0x2000) != 0 {
        fatal(&format!("SDL would not start: {}", sdl_error()));
    }
    // An ES 3.0 context: red, green, blue, alpha, no depth (the game's own buffer has it).
    for (a, v) in [(0, 8), (1, 8), (2, 8), (3, 0), (6, 0), (5, 1), (17, 3), (18, 0), (21, 4)] {
        (s.SDL_GL_SetAttribute)(a, v);
    }
    let windowed = std::env::var_os("NVV_WINDOW").is_some();
    let pos = 0x2FFF_0000;
    // NVV_HIDDEN (PC test runs): no window on the desktop; the game still draws and screenshots.
    let shown = if std::env::var_os("NVV_HIDDEN").is_some() { 0x8 } else { 0x4 };
    let window = (s.SDL_CreateWindow)(c"New Vegas".as_ptr(), pos, pos, 1280, 720, 0x2 | shown | if windowed { 0 } else { 0x1001 });
    if window.is_null() {
        fatal(&format!("no window: {}", sdl_error()));
    }
    if (s.SDL_GL_CreateContext)(window).is_null() {
        fatal(&format!("no OpenGL ES 3 context: {}", sdl_error()));
    }
    (s.SDL_ShowCursor)(0);
    let gl = load_gl();
    for (n, what) in [(0x1F00, "vendor"), (0x1F01, "renderer"), (0x1F02, "version")] {
        let p = (gl.glGetString)(n);
        if !p.is_null() {
            crate::info!("GL {what}: {}", CStr::from_ptr(p).to_string_lossy());
        }
    }
    let (mut fbo, mut rb, mut out) = (0, [0u32; 2], (0, 0));
    (s.SDL_GL_GetDrawableSize)(window, &mut out.0, &mut out.1);
    // NVV_SCALE unset or "auto": no more pixels than the screen shows (640x480 handhelds
    // draw 640x352, not 960x544 thrown away by the downscale), never more than 960x544.
    let k = env_num("NVV_SCALE").unwrap_or_else(|| auto_scale(out.0, out.1)).clamp(0.4, 1.34);
    // 1.33 and up: the Smart Pro's own 1280x720, with no stretching.
    let (w, h) = if k > 1.3 { (1280, 720) } else { (((W as f32 * k) as i32) & !15, ((H as f32 * k) as i32) & !7) };
    (gl.glGenFramebuffers)(1, &mut fbo);
    (gl.glBindFramebuffer)(FRAMEBUFFER, fbo);
    (gl.glGenRenderbuffers)(2, rb.as_mut_ptr());
    for (i, (format, at)) in [(0x8058, COLOR0), (0x81A6, DEPTH)].into_iter().enumerate() {
        (gl.glBindRenderbuffer)(RENDERBUFFER, rb[i]);
        (gl.glRenderbufferStorage)(RENDERBUFFER, format, w, h); // RGBA8, 24-bit depth
        (gl.glFramebufferRenderbuffer)(FRAMEBUFFER, at, RENDERBUFFER, rb[i]);
    }
    let status = (gl.glCheckFramebufferStatus)(FRAMEBUFFER);
    if status != 0x8CD5 {
        fatal(&format!("framebuffer {w}x{h} incomplete ({status:#x})"));
    }
    crate::info!("Drawing {w}x{h} on a {}x{} screen", out.0, out.1);
    BOUND.store(fbo, Ordering::Relaxed);
    let _ = SCREEN.set(Screen { gl, window: window as usize, fbo, w, h, out });
    viewport(0, 0, W, H);
    0
}

pub unsafe fn eglSwapInterval(_display: *mut c_void, interval: c_int) -> c_uint {
    let i = env_num("NVV_VSYNC").map_or(interval, |v| v as c_int);
    let r = (sdl().SDL_GL_SetSwapInterval)(i);
    crate::info!("Swap interval {i}: {}", if r == 0 { "set".into() } else { sdl_error() });
    1
}

static FRAME: AtomicU32 = AtomicU32::new(0);

pub unsafe fn vglSwapBuffers(_common_dialog: u8) {
    let s = screen();
    let n = FRAME.fetch_add(1, Ordering::Relaxed);
    let depth = [DEPTH];
    (s.gl.glBindFramebuffer)(FRAMEBUFFER, s.fbo);
    if let Ok(file) = std::env::var("NVV_SHOT") {
        // Every NVV_SHOT_AT frames: <file><frame>.ppm
        let every = env_num("NVV_SHOT_AT").unwrap_or(300.0) as u32;
        if n % every.max(1) == every.max(1) - 1 {
            shot(s, &format!("{file}{n}.ppm"));
        }
    }
    (s.gl.glInvalidateFramebuffer)(FRAMEBUFFER, 1, depth.as_ptr());
    (s.gl.glBindFramebuffer)(READ_FRAMEBUFFER, s.fbo);
    (s.gl.glBindFramebuffer)(DRAW_FRAMEBUFFER, 0);
    // Fullscreen can land after the window is made (Wayland/sway on ROCKNIX), so ask every frame.
    let mut out = s.out;
    (sdl().SDL_GL_GetDrawableSize)(s.window as P, &mut out.0, &mut out.1);
    let [x0, y0, x1, y1] = fit(out.0, out.1);
    if (x0, y0) != (0, 0) {
        (s.gl.glClearBufferfv)(0x1800, 0, [0.0f32, 0.0, 0.0, 1.0].as_ptr());
    }
    (s.gl.glBlitFramebuffer)(0, 0, s.w, s.h, x0, y0, x1, y1, GL_COLOR_BUFFER_BIT, 0x2601);
    (sdl().SDL_GL_SwapWindow)(s.window as P);
    pace();
    (s.gl.glBindFramebuffer)(FRAMEBUFFER, s.fbo);
    BOUND.store(s.fbo, Ordering::Relaxed);
    viewport(0, 0, W, H);
    if n < 400 {
        let e = (s.gl.glGetError)();
        if e != 0 {
            crate::warn!("GL error {e:#x} in frame {n}");
        }
    }
}

/// Holds the game to NVV_FPS (30 unless set; 0: as fast as it goes), where the display's own
/// swap interval does not.
fn pace() {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    static STEP: OnceLock<u64> = OnceLock::new();
    let step = *STEP.get_or_init(|| env_num("NVV_FPS").map_or(33_333, |f| if f > 0.0 { (1e6 / f) as u64 } else { 0 }));
    let now = unsafe { sceKernelGetProcessTimeWide() };
    let next = NEXT.load(Ordering::Relaxed);
    if step > 0 && next > now {
        std::thread::sleep(Duration::from_micros(next - now));
    }
    NEXT.store((next + step).max(now.saturating_sub(step / 2)), Ordering::Relaxed);
}

unsafe fn shot(s: &Screen, file: &str) {
    let mut px = vec![0u8; (s.w * s.h * 4) as usize];
    (s.gl.glReadPixels)(0, 0, s.w, s.h, 0x1908, 0x1401, px.as_mut_ptr().cast());
    let mut o = format!("P6 {} {} 255\n", s.w, s.h).into_bytes();
    for row in px.chunks_exact((s.w * 4) as usize).rev() {
        o.extend(row.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]));
    }
    let _ = std::fs::write(file, o);
}

pub unsafe fn glClearColor(r: f32, g: f32, b: f32, a: f32) {
    (screen().gl.glClearColor)(r, g, b, a)
}
pub unsafe fn glClear(mask: c_uint) {
    (screen().gl.glClear)(mask)
}

// ---------------------------------------------------------------- controls

pub unsafe fn sceCtrlSetSamplingMode(_mode: c_uint) -> c_int {
    0
}

/// NVV_KEYS plays buttons by itself, for tests: "120:X 200:DOWN 260:X" holds each for 6 frames
/// from its frame on.
fn script(frame: u32) -> u32 {
    static KEYS: OnceLock<Vec<(u32, u32)>> = OnceLock::new();
    KEYS.get_or_init(|| {
        std::env::var("NVV_KEYS").unwrap_or_default().split_whitespace().filter_map(|k| {
            let (at, name) = k.split_once(':')?;
            let b = match name {
                "X" => 0x4000, "O" => 0x2000, "SQ" => 0x8000, "TRI" => 0x1000,
                "UP" => 0x10, "RIGHT" => 0x20, "DOWN" => 0x40, "LEFT" => 0x80,
                "L" => 0x100, "R" => 0x200, "START" => 8, "SELECT" => 1,
                "L1" => 2, "R1" => 0x800, "FWD" => 1 << 30,
                _ => return None,
            };
            Some((at.parse().ok()?, b))
        }).collect()
    }).iter().filter(|(at, b)| frame >= *at && frame < at + if *b == 1 << 30 { 150 } else { 6 }).fold(0, |a, (_, b)| a | b)
}

pub fn bench() -> bool {
    static B: OnceLock<bool> = OnceLock::new();
    *B.get_or_init(|| std::env::var_os("NVV_BENCH").is_some())
}

/// Whether the test tour plays (`tour.rs`).
pub fn touring() -> bool {
    static T: OnceLock<bool> = OnceLock::new();
    *T.get_or_init(|| std::env::var_os("NVV_TOUR").is_some())
}

/// When the speed test first saw the game running, and went outside (microseconds, 0 not yet).
static BENCH_LIVE: AtomicU64 = AtomicU64::new(0);
static BENCH_OUT: AtomicU64 = AtomicU64::new(0);

/// Once a frame of the speed test: 1 when it is time to go outside, 2 after that.
pub fn bench_step() -> u32 {
    let now = unsafe { sceKernelGetProcessTimeWide() };
    let live = match BENCH_LIVE.load(Ordering::Relaxed) {
        0 => {
            BENCH_LIVE.store(now, Ordering::Relaxed);
            now
        }
        t => t,
    };
    match BENCH_OUT.load(Ordering::Relaxed) {
        0 if now - live > 12_000_000 => {
            BENCH_OUT.store(now, Ordering::Relaxed);
            crate::info!("BENCH: outside now; turning, then walking");
            1
        }
        0 => 0,
        t if now - t > 70_000_000 && !touring() => {
            crate::info!("BENCH: done");
            crate::log::shutdown();
            unsafe { sceKernelExitProcess(0) };
            2
        }
        _ => 2,
    }
}

/// The speed test's own hands: the menus' button until it is outside, then the sticks.
fn bench_pad(b: &mut u32, axes: &mut [i32; 4]) {
    let now = unsafe { sceKernelGetProcessTimeWide() };
    match BENCH_OUT.load(Ordering::Relaxed) {
        0 => {
            if now % 1_500_000 < 120_000 {
                *b |= 0x4000;
            }
        }
        _ if touring() => {}
        t => {
            let s = (now - t) / 1_000_000;
            if now % 1_500_000 < 120_000 {
                *b |= 0x4000;
            }
            axes[2] = if s < 45 { 16000 } else { 0 };
            axes[1] = if s >= 45 { -32000 } else { 0 };
        }
    }
}

thread_local! { static PAD: Cell<(usize, u32)> = const { Cell::new((0, 0)) }; }

/// The pad as the Vita's, with L1 and R1 as a DualShock's (0x400, 0x800): the triggers aim and
/// fire as the Vita's shoulder buttons do.
unsafe fn pad(data: *mut SceCtrlData) -> u32 {
    let s = sdl();
    let mut ev = [0u64; 16];
    let mut quit = false;
    while (s.SDL_PollEvent)(&mut ev) != 0 {
        quit |= ev[0] as u32 == 0x100;
    }
    if quit {
        crate::info!("Closed from outside");
        sceKernelExitProcess(0);
    }
    let (mut c, mut tries) = PAD.get();
    if c == 0 && tries % 60 == 0 {
        for i in 0..(s.SDL_NumJoysticks)() {
            if (s.SDL_IsGameController)(i) != 0 {
                c = (s.SDL_GameControllerOpen)(i) as usize;
                let m = (s.SDL_GameControllerMapping)(c as P);
                crate::info!("Controller {i} opened: {}", if m.is_null() { "no mapping".into() } else { CStr::from_ptr(m).to_string_lossy() });
                break;
            }
        }
    }
    tries = tries.wrapping_add(1);
    PAD.set((c, tries));
    let mut b = script(FRAME.load(Ordering::Relaxed));
    let mut axes = [0i32; 4];
    if b >> 30 & 1 != 0 {
        axes[1] = -32000;
        b &= !(1 << 30);
    }
    if bench() {
        bench_pad(&mut b, &mut axes);
    }
    if c != 0 {
        let c = c as P;
        let swap = std::env::var_os("NVV_SWAP_AB").is_some();
        // SDL: A 0, B 1, X 2, Y 3, back 4, start 6, stick clicks 7 8, shoulders 9 10, d-pad 11-14.
        let map = [
            (0, if swap { 0x2000 } else { 0x4000 }), (1, if swap { 0x4000 } else { 0x2000 }),
            (2, if swap { 0x1000 } else { 0x8000 }), (3, if swap { 0x8000 } else { 0x1000 }),
            (4, 1), (6, 8), (7, 2), (8, 4), (9, 2), (10, 0x800), (11, 0x10), (12, 0x40), (13, 0x80), (14, 0x20),
        ];
        for (n, bit) in map {
            if (s.SDL_GameControllerGetButton)(c, n) != 0 {
                b |= bit;
            }
        }
        for (i, a) in axes.iter_mut().enumerate() {
            let v = (s.SDL_GameControllerGetAxis)(c, i as c_int) as i32;
            if v.abs() > a.abs() {
                *a = v;
            }
        }
        for (a, bit) in [(4, 0x100), (5, 0x200)] {
            if (s.SDL_GameControllerGetAxis)(c, a) > 12000 {
                b |= bit;
            }
        }
    }
    // The keyboard, for the PC: W A S D, arrows, Enter cross, Backspace circle, E triangle, R square.
    let mut n = 0;
    let k = (s.SDL_GetKeyboardState)(&mut n);
    let held = |code: usize| cfg!(windows) && code < n as usize && *k.add(code) != 0;
    for (code, bit) in [(82, 0x10), (81, 0x40), (80, 0x80), (79, 0x20), (40, 0x4000), (42, 0x2000), (8, 0x1000), (21, 0x8000), (41, 8), (43, 1), (225, 0x100), (224, 0x200), (20, 0x400), (9, 0x800)] {
        if held(code) {
            b |= bit;
        }
    }
    for (code, axis, v) in [(26, 1, -32000), (22, 1, 32000), (4, 0, -32000), (7, 0, 32000), (12, 3, -20000), (14, 3, 20000), (13, 2, -20000), (15, 2, 20000)] {
        if held(code) {
            axes[axis] = v;
        }
    }
    let d = &mut *data;
    let u = |v: i32| ((v >> 8) + 128).clamp(0, 255) as u8;
    (d.lx, d.ly, d.rx, d.ry) = (u(axes[0]), u(axes[1]), u(axes[2]), u(axes[3]));
    d.buttons = b;
    b
}

thread_local! { static LAST: Cell<(u32, [u8; 4])> = const { Cell::new((0, [128; 4])) }; }

pub unsafe fn sceCtrlPeekBufferPositive(_port: c_int, data: *mut SceCtrlData, _count: c_int) -> c_int {
    let b = pad(data);
    let d = &mut *data;
    LAST.set((b, [d.lx, d.ly, d.rx, d.ry]));
    d.buttons = b & !0xC06; // the DualShock's own only in the extended read
    1
}
pub unsafe fn sceCtrlPeekBufferPositiveExt2(port: c_int, data: *mut SceCtrlData, _count: c_int) -> c_int {
    if port != 0 {
        return -1;
    }
    let (b, a) = LAST.get();
    let d = &mut *data;
    d.buttons = b;
    [d.lx, d.ly, d.rx, d.ry] = a;
    1
}

pub unsafe fn sceTouchSetSamplingState(_port: c_uint, _state: c_uint) -> c_int {
    0
}
pub unsafe fn sceTouchPeek(_port: c_uint, _data: *mut SceTouchData, _count: c_uint) -> c_int {
    -1
}
pub unsafe fn sceMotionStartSampling() -> c_int {
    -1
}
pub unsafe fn sceMotionStopSampling() -> c_int {
    0
}
pub unsafe fn sceMotionMagnetometerOff() -> c_int {
    0
}
pub unsafe fn sceMotionSetGyroBiasCorrection(_on: c_int) -> c_int {
    0
}
pub unsafe fn sceMotionSetDeadband(_on: c_int) -> c_int {
    0
}
pub unsafe fn sceMotionGetState(_state: *mut SceMotionState) -> c_int {
    -1
}

// ---------------------------------------------------------------- sound

static GRAIN_BYTES: AtomicU32 = AtomicU32::new(2048);

pub unsafe fn sceAudioOutOpenPort(_ty: c_int, len: c_int, freq: c_int, _mode: c_int) -> c_int {
    GRAIN_BYTES.store(len as u32 * 4, Ordering::Relaxed);
    let want = AudioSpec { freq, format: 0x8010, channels: 2, silence: 0, samples: len as u16 * 2, padding: 0, size: 0, callback: core::ptr::null_mut(), userdata: core::ptr::null_mut() };
    let dev = (sdl().SDL_OpenAudioDevice)(core::ptr::null(), 0, &want, core::ptr::null_mut(), 0);
    if dev == 0 {
        crate::warn!("Audio: {}", sdl_error());
        return -1;
    }
    (sdl().SDL_PauseAudioDevice)(dev, 0);
    dev as c_int
}

/// Blocks until no more than three buffers wait, as the Vita's port paces the mixer.
pub unsafe fn sceAudioOutOutput(port: c_int, buf: *const c_void) -> c_int {
    let s = sdl();
    let n = GRAIN_BYTES.load(Ordering::Relaxed);
    let t = Instant::now();
    while (s.SDL_GetQueuedAudioSize)(port as u32) > 3 * n && t.elapsed() < Duration::from_millis(200) {
        std::thread::sleep(Duration::from_millis(2));
    }
    (s.SDL_QueueAudio)(port as u32, buf, n)
}

// ---------------------------------------------------------------- memory, threads, time

pub unsafe fn sceKernelGetFreeMemorySize(info: *mut SceKernelFreeMemorySizeInfo) -> c_int {
    let free = std::fs::read_to_string("/proc/meminfo").ok().and_then(|t| {
        t.lines().find_map(|l| l.strip_prefix("MemAvailable:")).and_then(|l| l.split_whitespace().next()?.parse::<u64>().ok())
    });
    let i = &mut *info;
    i.size_user = (free.unwrap_or(512 << 10) << 10).min(1 << 30) as c_int;
    i.size_cdram = 64 << 20;
    i.size_phycont = 0;
    0
}
pub unsafe fn sceAppMgrGrowMemory(_size: c_uint, _kill: c_int) -> c_int {
    -1
}
pub unsafe fn sceKernelAllocMemBlock(_n: *const c_char, _t: c_uint, _s: c_uint, _o: *mut c_void) -> SceUID {
    -1
}
pub unsafe fn sceKernelGetMemBlockBase(_uid: SceUID, _base: *mut *mut c_void) -> c_int {
    -1
}
pub unsafe fn sceKernelFreeMemBlock(_uid: SceUID) -> c_int {
    0
}

/// The process's memory in use (its resident pages), under the name the reports read.
pub unsafe fn mallinfo() -> MallInfo {
    let pages = std::fs::read_to_string("/proc/self/statm").ok().and_then(|t| t.split_whitespace().nth(1)?.parse::<usize>().ok());
    MallInfo { uordblks: pages.unwrap_or(0) * 4096, ..Default::default() }
}

fn khz(path: &str) -> c_int {
    std::fs::read_to_string(path).ok().and_then(|t| t.trim().parse::<c_int>().ok()).map_or(0, |k| k / 1000)
}
pub unsafe fn scePowerGetArmClockFrequency() -> c_int {
    khz("/sys/devices/system/cpu/cpu0/cpufreq/scaling_cur_freq")
}
pub unsafe fn scePowerGetBusClockFrequency() -> c_int {
    0
}
pub unsafe fn scePowerGetGpuClockFrequency() -> c_int {
    0
}
pub unsafe fn scePowerGetGpuXbarClockFrequency() -> c_int {
    0
}

// Threads are not really pinned: Linux spreads them over the four cores better, and a pinned
// main thread would hand its one core down to every thread it starts. The core asked for is
// remembered for the load report.
thread_local! { static CORE: Cell<c_int> = const { Cell::new(0) }; }
pub unsafe fn sceKernelGetThreadId() -> SceUID {
    0
}
pub unsafe fn sceKernelChangeThreadCpuAffinityMask(_id: SceUID, mask: c_int) -> c_int {
    CORE.set((mask >> 16).trailing_zeros().min(3) as c_int);
    0
}
pub unsafe fn sceKernelGetCpuId() -> c_int {
    CORE.get()
}
pub unsafe fn sceKernelChangeThreadPriority(_id: SceUID, _priority: c_int) -> c_int {
    0
}
pub unsafe fn sceKernelDelayThread(usec: c_uint) -> c_int {
    std::thread::sleep(Duration::from_micros(usec as u64));
    0
}

pub unsafe fn sceKernelGetProcessTimeWide() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    static LAST: AtomicU64 = AtomicU64::new(0);
    let t = START.get_or_init(Instant::now).elapsed().as_micros() as u64 + 1;
    LAST.fetch_max(t, Ordering::Relaxed).max(t)
}

pub unsafe fn sceKernelExitProcess(res: c_int) -> c_int {
    if SCREEN.get().is_some() {
        (sdl().SDL_Quit)();
    }
    std::process::exit(res)
}

/// Starts the program again in this one's place (loading a save, back to the main menu).
pub fn restart() {
    let Ok(exe) = std::env::current_exe() else { return };
    unsafe {
        if SCREEN.get().is_some() {
            (sdl().SDL_Quit)();
        }
    }
    let mut c = std::process::Command::new(exe);
    c.args(std::env::args_os().skip(1));
    #[cfg(unix)]
    {
        let e = std::os::unix::process::CommandExt::exec(&mut c);
        crate::log::after_shutdown(&format!("Restart failed: {e}"));
    }
    #[cfg(not(unix))]
    {
        let _ = c.spawn();
    }
    std::process::exit(0)
}

#[allow(dead_code)]
type Unused = GlFn;

#[cfg(test)]
mod tests {
    #[test]
    fn picture_fits_the_screen() {
        use super::{auto_scale, fit};
        assert_eq!(fit(1280, 720), [0, 0, 1280, 720]);
        assert_eq!(fit(960, 544), [0, 0, 960, 544]);
        assert_eq!(fit(640, 480), [0, 60, 640, 420]);
        assert_eq!(fit(720, 720), [0, 157, 720, 562]);
        assert_eq!(fit(2560, 1080), [320, 0, 2240, 1080]);
        assert_eq!(auto_scale(640, 480), 0.6875);
        assert_eq!(auto_scale(1280, 720), 1.0);
        assert_eq!(auto_scale(720, 720), 0.75);
        assert_eq!(auto_scale(960, 544), 1.0);
    }
}
