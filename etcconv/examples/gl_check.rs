//! Dev tool: checks `etc2_decode` (and the encoder's output) against the real OpenGL driver's
//! ETC2 decoder (desktop GL 4.3 has ETC2 in core). Windows only, std only: user32/gdi32/
//! opengl32 are loaded at run time. A hidden window gets a legacy context; each test uploads
//! blocks with glCompressedTexImage2D and reads the texels back with glGetTexImage.
//!
//!   cargo run --release --example gl_check
#![allow(non_snake_case, clippy::missing_transmute_annotations)]

#[path = "../tests/common/mod.rs"]
mod common;

use etcconv::enc::{self, Eff, Rgb};
use etcconv::etc2_decode::*;
use std::ffi::c_void;

#[repr(C)]
struct Pfd {
    n_size: u16,
    n_version: u16,
    flags: u32,
    pixel_type: u8,
    color_bits: u8,
    bits: [u8; 6],
    alpha_bits: u8,
    alpha_shift: u8,
    accum: [u8; 5],
    depth: u8,
    stencil: u8,
    aux: u8,
    layer: u8,
    reserved: u8,
    masks: [u32; 3],
}

extern "system" {
    fn LoadLibraryA(name: *const u8) -> isize;
    fn GetProcAddress(h: isize, name: *const u8) -> *const c_void;
}

struct Gl {
    gen_textures: extern "system" fn(i32, *mut u32),
    bind_texture: extern "system" fn(u32, u32),
    tex_parameteri: extern "system" fn(u32, u32, i32),
    get_tex_image: extern "system" fn(u32, i32, u32, u32, *mut c_void),
    get_error: extern "system" fn() -> u32,
    get_string: extern "system" fn(u32) -> *const u8,
    compressed_tex_image_2d: extern "system" fn(u32, i32, u32, i32, i32, i32, i32, *const c_void),
}

fn load() -> Gl {
    unsafe {
        let u32l = LoadLibraryA(b"user32.dll\0".as_ptr());
        let g32 = LoadLibraryA(b"gdi32.dll\0".as_ptr());
        let ogl = LoadLibraryA(b"opengl32.dll\0".as_ptr());
        assert!(u32l != 0 && g32 != 0 && ogl != 0, "cannot load user32/gdi32/opengl32");
        macro_rules! sym {
            ($lib:expr, $name:literal) => {{
                let p = GetProcAddress($lib, concat!($name, "\0").as_ptr());
                assert!(!p.is_null(), concat!("missing ", $name));
                std::mem::transmute::<*const c_void, usize>(p)
            }};
        }
        let create_window: extern "system" fn(u32, *const u8, *const u8, u32, i32, i32, i32, i32, isize, isize, isize, *mut c_void) -> isize = std::mem::transmute(sym!(u32l, "CreateWindowExA"));
        let get_dc: extern "system" fn(isize) -> isize = std::mem::transmute(sym!(u32l, "GetDC"));
        let choose: extern "system" fn(isize, *const Pfd) -> i32 = std::mem::transmute(sym!(g32, "ChoosePixelFormat"));
        let setpf: extern "system" fn(isize, i32, *const Pfd) -> i32 = std::mem::transmute(sym!(g32, "SetPixelFormat"));
        let wgl_create: extern "system" fn(isize) -> isize = std::mem::transmute(sym!(ogl, "wglCreateContext"));
        let wgl_make: extern "system" fn(isize, isize) -> i32 = std::mem::transmute(sym!(ogl, "wglMakeCurrent"));
        let wgl_proc: extern "system" fn(*const u8) -> *const c_void = std::mem::transmute(sym!(ogl, "wglGetProcAddress"));

        let hwnd = create_window(0, b"STATIC\0".as_ptr(), b"etc2\0".as_ptr(), 0, 0, 0, 64, 64, 0, 0, 0, std::ptr::null_mut());
        assert!(hwnd != 0, "CreateWindowEx failed");
        let hdc = get_dc(hwnd);
        let pfd = Pfd {
            n_size: std::mem::size_of::<Pfd>() as u16,
            n_version: 1,
            flags: 4 | 0x20,
            pixel_type: 0,
            color_bits: 32,
            bits: [0; 6],
            alpha_bits: 8,
            alpha_shift: 0,
            accum: [0; 5],
            depth: 24,
            stencil: 8,
            aux: 0,
            layer: 0,
            reserved: 0,
            masks: [0; 3],
        };
        let f = choose(hdc, &pfd);
        assert!(f != 0 && setpf(hdc, f, &pfd) != 0, "pixel format");
        let ctx = wgl_create(hdc);
        assert!(ctx != 0 && wgl_make(hdc, ctx) != 0, "wglCreateContext/MakeCurrent failed");
        let cti = wgl_proc(b"glCompressedTexImage2D\0".as_ptr());
        assert!(!cti.is_null(), "glCompressedTexImage2D missing");
        Gl {
            gen_textures: std::mem::transmute(sym!(ogl, "glGenTextures")),
            bind_texture: std::mem::transmute(sym!(ogl, "glBindTexture")),
            tex_parameteri: std::mem::transmute(sym!(ogl, "glTexParameteri")),
            get_tex_image: std::mem::transmute(sym!(ogl, "glGetTexImage")),
            get_error: std::mem::transmute(sym!(ogl, "glGetError")),
            get_string: std::mem::transmute(sym!(ogl, "glGetString")),
            compressed_tex_image_2d: std::mem::transmute(cti),
        }
    }
}

const GL_RGB8_ETC2: u32 = 0x9274;
const GL_RGB8_PUNCH: u32 = 0x9276;
const GL_RGBA8_EAC: u32 = 0x9278;

impl Gl {
    fn s(&self, name: u32) -> String {
        unsafe {
            let p = (self.get_string)(name);
            if p.is_null() {
                return "?".into();
            }
            std::ffi::CStr::from_ptr(p as *const _).to_string_lossy().into_owned()
        }
    }
    /// Decodes `data` (w x h texels) with the driver.
    fn decode(&self, kind: u8, w: i32, h: i32, data: &[u8]) -> Result<Vec<u8>, String> {
        let fmt = match kind {
            1 => GL_RGB8_ETC2,
            2 => GL_RGB8_PUNCH,
            _ => GL_RGBA8_EAC,
        };
        self.decode_fmt(fmt, w, h, data)
    }
    fn decode_fmt(&self, fmt: u32, w: i32, h: i32, data: &[u8]) -> Result<Vec<u8>, String> {
        unsafe {
            while (self.get_error)() != 0 {}
            let mut tex = 0u32;
            (self.gen_textures)(1, &mut tex);
            (self.bind_texture)(0x0DE1, tex);
            (self.tex_parameteri)(0x0DE1, 0x2801, 0x2600);
            (self.compressed_tex_image_2d)(0x0DE1, 0, fmt, w, h, 0, data.len() as i32, data.as_ptr() as *const c_void);
            let e = (self.get_error)();
            if e != 0 {
                return Err(format!("glCompressedTexImage2D error 0x{e:x}"));
            }
            let mut out = vec![0u8; (w * h * 4) as usize];
            (self.get_tex_image)(0x0DE1, 0, 0x1908, 0x1401, out.as_mut_ptr() as *mut c_void);
            let e = (self.get_error)();
            if e != 0 {
                return Err(format!("glGetTexImage error 0x{e:x}"));
            }
            Ok(out)
        }
    }
}

fn mode_name(kind: u8, b: &[u8]) -> &'static str {
    let hi = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
    let punch = kind == 2;
    let diff = (hi >> 1) & 1;
    let s3 = |v: u32| ((v as i32) << 29) >> 29;
    let (r, g, bl) = (((hi >> 27) & 31) as i32, ((hi >> 19) & 31) as i32, ((hi >> 11) & 31) as i32);
    if !punch && diff == 0 {
        "individual"
    } else if !(0..=31).contains(&(r + s3((hi >> 24) & 7))) {
        "T"
    } else if !(0..=31).contains(&(g + s3((hi >> 16) & 7))) {
        "H"
    } else if !(0..=31).contains(&(bl + s3((hi >> 8) & 7))) {
        "planar"
    } else {
        "differential"
    }
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

/// Compares my decode with the driver's for a set of blocks laid out as a (bw x bh) block grid.
fn compare(gl: &Gl, kind: u8, bw: usize, bh: usize, blocks: &[u8], label: &str) -> bool {
    let (w, h) = (bw * 4, bh * 4);
    let mine = decode_level(kind, w as u32, h as u32, blocks);
    let theirs = match gl.decode(kind, w as i32, h as i32, blocks) {
        Ok(t) => t,
        Err(e) => {
            println!("{label}: {e}");
            return false;
        }
    };
    let bs = block_bytes(kind);
    let (mut bad_blocks, mut transp_rgb_nonzero, mut transp_total) = (0usize, 0usize, 0usize);
    let mut modes: std::collections::BTreeMap<&str, (usize, usize)> = Default::default();
    for by in 0..bh {
        for bx in 0..bw {
            let bi = by * bw + bx;
            let blk = &blocks[bi * bs..(bi + 1) * bs];
            let rgb_blk = if kind == 3 { &blk[8..] } else { blk };
            let mode = mode_name(kind, rgb_blk);
            let mut bad = false;
            for y in 0..4 {
                for x in 0..4 {
                    let o = ((by * 4 + y) * w + bx * 4 + x) * 4;
                    let (a, b) = (&mine[o..o + 4], &theirs[o..o + 4]);
                    if kind == 2 && b[3] == 0 {
                        transp_total += 1;
                        if a[3] != 0 {
                            bad = true;
                        }
                        if b[0] != 0 || b[1] != 0 || b[2] != 0 {
                            transp_rgb_nonzero += 1;
                        }
                        continue;
                    }
                    if a != b {
                        bad = true;
                    }
                }
            }
            let e = modes.entry(mode).or_insert((0, 0));
            e.0 += 1;
            if bad {
                e.1 += 1;
                bad_blocks += 1;
                if bad_blocks <= 3 {
                    let px_m: Vec<_> = (0..16).map(|i| { let o = (((by * 4 + i / 4) * w) + bx * 4 + i % 4) * 4; (mine[o], mine[o+1], mine[o+2], mine[o+3]) }).collect();
                    let px_t: Vec<_> = (0..16).map(|i| { let o = (((by * 4 + i / 4) * w) + bx * 4 + i % 4) * 4; (theirs[o], theirs[o+1], theirs[o+2], theirs[o+3]) }).collect();
                    println!("  MISMATCH {mode} block {:02x?}\n    mine   {:?}\n    driver {:?}", blk, px_m, px_t);
                }
            }
        }
    }
    let n = bw * bh;
    println!("{label}: {} blocks, {} mismatching ({})  modes {:?}{}", n, bad_blocks, if bad_blocks == 0 { "OK" } else { "FAIL" }, modes,
        if kind == 2 { format!("  transparent texels {transp_total}, with non-zero driver RGB {transp_rgb_nonzero}") } else { String::new() });
    bad_blocks == 0
}

fn main() {
    let gl = load();
    println!("GL_RENDERER {} | GL_VERSION {}", gl.s(0x1F01), gl.s(0x1F02));
    let args: Vec<String> = std::env::args().collect();
    if args.len() == 3 {
        folder_mode(&gl, &args[1], &args[2]);
        return;
    }
    let mut ok = true;
    let mut rng = Rng(0x1234_5678_9ABC_DEF1);

    // 1. random blocks: every bit pattern is a block
    for kind in 1..=3u8 {
        let (bw, bh) = (256, 256);
        let bs = block_bytes(kind);
        let mut blocks = vec![0u8; bw * bh * bs];
        for ch in blocks.chunks_mut(8) {
            ch.copy_from_slice(&rng.next().to_le_bytes());
        }
        if kind == 3 {
            // keep EAC multipliers non-zero in this pass; zero is checked below
            for b in blocks.chunks_mut(16) {
                if b[1] >> 4 == 0 {
                    b[1] |= 0x10;
                }
            }
        }
        ok &= compare(&gl, kind, bw, bh, &blocks, &format!("random kind {kind}"));
    }
    // EAC multiplier 0
    {
        let (bw, bh) = (128, 128);
        let mut blocks = vec![0u8; bw * bh * 16];
        for ch in blocks.chunks_mut(8) {
            ch.copy_from_slice(&rng.next().to_le_bytes());
        }
        for b in blocks.chunks_mut(16) {
            b[1] &= 0x0F;
        }
        ok &= compare(&gl, 3, bw, bh, &blocks, "random EAC, multiplier 0");
    }

    // 2. what the encoder produces, at every effort, from several patterns
    for q in 0..3u8 {
        let eff = Eff::new(q);
        for kind in 1..=3u8 {
            let (w, h) = (256usize, 256usize);
            let mut blocks = Vec::new();
            for pat in 0..7u32 {
                let img = common::pattern(pat, w, h, 11 + pat as u64);
                for by in 0..h / 4 {
                    for bx in 0..w / 4 {
                        let mut px: [Rgb; 16] = [[0; 3]; 16];
                        let mut a = [255u8; 16];
                        let mut active = 0xFFFFu16;
                        for i in 0..16 {
                            let o = ((by * 4 + i / 4) * w + bx * 4 + i % 4) * 4;
                            px[i] = [img[o] as i32, img[o + 1] as i32, img[o + 2] as i32];
                            a[i] = img[o + 3];
                            if kind == 2 && img[o + 3] < 128 {
                                active &= !(1 << i);
                            }
                        }
                        if kind == 3 {
                            blocks.extend_from_slice(&enc::encode_alpha(&a, &eff).0);
                        }
                        let (cb, err) = enc::encode_rgb(&px, active, kind == 2, &eff);
                        // the encoder's own error figure must be what the decoder gives
                        let dec = decode_block(if kind == 3 { 1 } else { kind }, &cb);
                        let mut e2 = 0u32;
                        for i in 0..16 {
                            if active >> i & 1 == 1 {
                                for c in 0..3 {
                                    let d = px[i][c] - dec[i * 4 + c] as i32;
                                    e2 += (d * d) as u32;
                                }
                            } else if dec[i * 4 + 3] != 0 {
                                panic!("transparent texel decodes opaque");
                            }
                        }
                        assert_eq!(err, e2, "encoder error figure differs from decode (kind {kind}, q {q}, block {cb:02x?})");
                        blocks.extend_from_slice(&cb);
                    }
                }
            }
            let nblocks = blocks.len() / block_bytes(kind);
            // lay the blocks out in a grid 256 blocks wide
            let bw = 256;
            let bh = nblocks.div_ceil(bw);
            blocks.resize(bw * bh * block_bytes(kind), 0);
            ok &= compare(&gl, kind, bw, bh, &blocks, &format!("encoder output q{q} kind {kind}"));
        }
    }
    println!("{}", if ok { "ALL OK: the decoder matches the driver" } else { "FAILED" });
    std::process::exit(if ok { 0 } else { 1 });
}

/// `gl_check <original dir> <converted dir>`: for every .dds in the converted dir, decodes every
/// level with the driver (the DXT original through S3TC, the converted file through ETC2),
/// checks that `etc2_decode` agrees with the driver exactly and reports the PSNR between the
/// driver's two decodes (no code of this crate involved in that figure).
fn folder_mode(gl: &Gl, orig: &str, conv: &str) {
    let u32_at = |b: &[u8], o: usize| u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
    let mut names: Vec<_> = std::fs::read_dir(conv).unwrap().flatten().map(|e| e.file_name()).collect();
    names.sort();
    let (mut files, mut levels, mut mismatches) = (0, 0, 0);
    let (mut sum_psnr, mut sum_a, mut na) = (0f64, 0f64, 0);
    let (mut tot_sse, mut tot_n, mut tot_sse_a, mut tot_na) = (0f64, 0f64, 0f64, 0f64);
    for name in names {
        let (po, pc) = (std::path::Path::new(orig).join(&name), std::path::Path::new(conv).join(&name));
        let (Ok(a), Ok(b)) = (std::fs::read(&po), std::fs::read(&pc)) else { continue };
        if &b[32..36] != b"ETC2" || a.len() != b.len() {
            continue;
        }
        let kind = b[36];
        let (w, h, mips) = (u32_at(&b, 16) as usize, u32_at(&b, 12) as usize, u32_at(&b, 28).max(1) as usize);
        let src_fmt = match &b[84..88] {
            b"DXT1" => 0x83F1u32,
            b"DXT3" => 0x83F2,
            _ => 0x83F3,
        };
        let bs = if &b[84..88] == b"DXT1" { 8 } else { 16 };
        let mut off = 128;
        let (mut sse, mut n, mut sse_a, mut n_a) = (0f64, 0f64, 0f64, 0f64);
        for l in 0..mips {
            let (lw, lh) = ((w >> l).max(1), (h >> l).max(1));
            let size = lw.div_ceil(4) * lh.div_ceil(4) * bs;
            if off + size > a.len() {
                break;
            }
            let src = gl.decode_fmt(src_fmt, lw as i32, lh as i32, &a[off..off + size]).expect("S3TC upload");
            let dst = gl.decode(kind, lw as i32, lh as i32, &b[off..off + size]).expect("ETC2 upload");
            let mine = decode_level(kind, lw as u32, lh as u32, &b[off..off + size]);
            if std::env::var("DXT_CHECK").is_ok() {
                let fmt = match bs { 8 => etcconv::dxt::SrcFmt::Dxt1, _ if src_fmt == 0x83F2 => etcconv::dxt::SrcFmt::Dxt3, _ => etcconv::dxt::SrcFmt::Dxt5 };
                let (bw, mut worst, mut cnt) = (lw.div_ceil(4), 0i32, 0usize);
                for (bi, blk) in a[off..off + size].chunks_exact(bs).enumerate() {
                    let (px, _) = etcconv::dxt::decode_block(fmt, blk);
                    for i in 0..16 {
                        let (x, y) = ((bi % bw) * 4 + i % 4, (bi / bw) * 4 + i / 4);
                        if x < lw && y < lh {
                            let g = &src[(y * lw + x) * 4..(y * lw + x) * 4 + 4];
                            let d = (0..4).map(|c| (g[c] as i32 - px[i * 4 + c] as i32).abs()).max().unwrap();
                            if d > 0 { cnt += 1; }
                            worst = worst.max(d);
                        }
                    }
                }
                if l == 0 { println!("DXTCHK {} level0 {}x{} differing texels {} worst {}", name.to_string_lossy(), lw, lh, cnt, worst); }
            }
            levels += 1;
            let transp = |p: &[u8]| kind == 2 && p[3] == 0;
            for i in 0..lw * lh {
                let (s, d, m) = (&src[i * 4..i * 4 + 4], &dst[i * 4..i * 4 + 4], &mine[i * 4..i * 4 + 4]);
                if (transp(d) && m[3] != 0) || (!transp(d) && d != m) {
                    mismatches += 1;
                }
                if kind == 2 && (s[3] < 128) != (d[3] == 0) {
                    // DXT transparency vs ETC2 punchthrough: counted as a mismatch too
                    mismatches += 1;
                }
                if transp(d) {
                    continue;
                }
                for c in 0..3 {
                    let e = s[c] as f64 - d[c] as f64;
                    sse += e * e;
                }
                n += 3.0;
                if kind == 3 {
                    let e = s[3] as f64 - d[3] as f64;
                    sse_a += e * e;
                    n_a += 1.0;
                }
            }
            off += size;
        }
        if std::env::var("GL_VERBOSE").is_ok() {
            println!("{} kind {} {:.2}", name.to_string_lossy(), kind, if sse == 0.0 { 99.0 } else { 10.0 * (65025.0 / (sse / n)).log10() });
        }
        files += 1;
        let p = if sse == 0.0 { 60.0 } else { (10.0 * (65025.0 / (sse / n)).log10()).min(60.0) };
        sum_psnr += p;
        tot_sse += sse;
        tot_n += n;
        if kind == 3 && n_a > 0.0 {
            sum_a += if sse_a == 0.0 { 60.0 } else { (10.0 * (65025.0 / (sse_a / n_a)).log10()).min(60.0) };
            na += 1;
            tot_sse_a += sse_a;
            tot_na += n_a;
        }
    }
    println!("{files} files, {levels} levels decoded by the driver (S3TC original vs ETC2 converted); my decoder disagrees with the driver on {mismatches} texels");
    println!("driver-measured PSNR RGB: {:.2} dB per texture (capped at 60), {:.2} dB over all texels", sum_psnr / files.max(1) as f64, 10.0 * (65025.0 / (tot_sse / tot_n.max(1.0)).max(1e-9)).log10());
    if na > 0 {
        println!("driver-measured PSNR alpha ({na} RGBA8 EAC files): {:.2} dB per texture, {:.2} dB over all texels", sum_a / na as f64, 10.0 * (65025.0 / (tot_sse_a / tot_na).max(1e-9)).log10());
    }
    std::process::exit(if mismatches == 0 { 0 } else { 1 });
}
