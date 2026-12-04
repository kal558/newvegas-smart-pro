//! ETC2 decoder (RGB8, RGB8 with punchthrough alpha, RGBA8 with EAC alpha) following the
//! Khronos Data Format Specification / OpenGL ES 3.0 spec, section "ETC2 Compressed Texture
//! Image Formats". Dependency free (std only, no `use crate`): copy this one file into the
//! engine.
//!
//! Block kinds, as stored in the converted DDS header (byte 36 after the "ETC2" tag):
//!   1 = `COMPRESSED_RGB8_ETC2`                       (8-byte blocks)
//!   2 = `COMPRESSED_RGB8_PUNCHTHROUGH_ALPHA1_ETC2`   (8-byte blocks)
//!   3 = `COMPRESSED_RGBA8_ETC2_EAC`                  (16-byte blocks: EAC alpha, then RGB8)
//!
//! Bit layout (the 8 bytes read as one big-endian u64, bit 63 = MSB of byte 0):
//!  * individual (diff = 0): R1 R2 G1 G2 B1 B2 (4 bits each, replicated to 8) at 63..40
//!  * differential (diff = 1): R G B (5 bits) with signed 3-bit deltas: 63..59 / 58..56, etc.
//!  * both: table 1 = bits 39..37, table 2 = 36..34, diff = bit 33, flip = bit 32;
//!    pixel selectors: MSB of pixel p at bit 16+p, LSB at bit p, p = x*4 + y.
//!  * differential with R+dR outside 0..31: T mode; G+dG outside: H mode; B+dB outside:
//!    planar mode.
//!  * punchthrough formats: bit 33 is the "opaque" bit and the individual mode does not
//!    exist; with opaque = 0 selector 2 (msb 1, lsb 0) is transparent (RGBA 0,0,0,0 here).
//!  * EAC alpha: byte 0 base, byte 1 = multiplier << 4 | table, then sixteen 3-bit selectors
//!    (pixel 0 in the top bits, p = x*4 + y).

pub const KIND_RGB8: u8 = 1;
pub const KIND_RGB8_A1: u8 = 2;
pub const KIND_RGBA8_EAC: u8 = 3;

/// ETC1 intensity modifier pairs (small, large): selector 0 = +small, 1 = +large,
/// 2 = -small, 3 = -large.
pub const ETC1_MOD: [[i32; 2]; 8] = [[2, 8], [5, 17], [9, 29], [13, 42], [18, 60], [24, 80], [33, 106], [47, 183]];

/// T/H mode distances.
pub const DIST: [i32; 8] = [3, 6, 11, 16, 23, 32, 41, 64];

/// EAC alpha modifier tables.
pub const EAC_MOD: [[i32; 8]; 16] = [
    [-3, -6, -9, -15, 2, 5, 8, 14],
    [-3, -7, -10, -13, 2, 6, 9, 12],
    [-2, -5, -8, -13, 1, 4, 7, 12],
    [-2, -4, -6, -13, 1, 3, 5, 12],
    [-3, -6, -8, -12, 2, 5, 7, 11],
    [-3, -7, -9, -11, 2, 6, 8, 10],
    [-4, -7, -8, -11, 3, 6, 7, 10],
    [-3, -5, -8, -11, 2, 4, 7, 10],
    [-2, -6, -8, -10, 1, 5, 7, 9],
    [-2, -5, -8, -10, 1, 4, 7, 9],
    [-2, -4, -8, -10, 1, 3, 7, 9],
    [-2, -5, -7, -10, 1, 4, 6, 9],
    [-3, -4, -7, -10, 2, 3, 6, 9],
    [-1, -2, -3, -10, 0, 1, 2, 9],
    [-4, -6, -8, -9, 3, 5, 7, 8],
    [-3, -5, -7, -9, 2, 4, 6, 8],
];

/// Bytes per 4x4 block of a kind.
pub fn block_bytes(kind: u8) -> usize {
    if kind == KIND_RGBA8_EAC {
        16
    } else {
        8
    }
}

#[inline]
fn clamp255(v: i32) -> u8 {
    v.clamp(0, 255) as u8
}

#[inline]
fn ex4(v: u32) -> i32 {
    (v * 17) as i32
}

#[inline]
fn ex5(v: i32) -> i32 {
    (v << 3) | (v >> 2)
}

#[inline]
fn ex6(v: i32) -> i32 {
    (v << 2) | (v >> 4)
}

#[inline]
fn ex7(v: i32) -> i32 {
    (v << 1) | (v >> 6)
}

#[inline]
fn sext3(v: u32) -> i32 {
    ((v as i32) << 29) >> 29
}

/// Decodes the colour part (8 bytes) of a block. `punch`: the punchthrough variant.
/// Returns 16 RGBA texels in row-major order (index y*4+x).
fn decode_rgb(b: &[u8], punch: bool) -> [u8; 64] {
    let w = u64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]);
    let hi = (w >> 32) as u32;
    let lo = w as u32;
    let diff = (hi >> 1) & 1;
    let flip = hi & 1;
    let opaque = if punch { diff == 1 } else { true };
    let mut out = [255u8; 64];

    // Per-pixel palette index tables, filled by each mode.
    let sel = |p: usize| -> usize { ((((lo >> (16 + p)) & 1) << 1) | ((lo >> p) & 1)) as usize };
    // (x,y) -> p
    let pidx = |x: usize, y: usize| x * 4 + y;

    let mut put = |x: usize, y: usize, c: [i32; 3], transparent: bool| {
        let o = (y * 4 + x) * 4;
        if transparent {
            out[o] = 0;
            out[o + 1] = 0;
            out[o + 2] = 0;
            out[o + 3] = 0;
        } else {
            out[o] = clamp255(c[0]);
            out[o + 1] = clamp255(c[1]);
            out[o + 2] = clamp255(c[2]);
            out[o + 3] = 255;
        }
    };

    // Mode.
    #[derive(PartialEq)]
    enum Mode {
        Individual,
        Differential,
        T,
        H,
        Planar,
    }
    let r5 = ((hi >> 27) & 31) as i32;
    let g5 = ((hi >> 19) & 31) as i32;
    let b5 = ((hi >> 11) & 31) as i32;
    let dr = sext3((hi >> 24) & 7);
    let dg = sext3((hi >> 16) & 7);
    let db = sext3((hi >> 8) & 7);
    let mode = if !punch && diff == 0 {
        Mode::Individual
    } else if !(0..=31).contains(&(r5 + dr)) {
        Mode::T
    } else if !(0..=31).contains(&(g5 + dg)) {
        Mode::H
    } else if !(0..=31).contains(&(b5 + db)) {
        Mode::Planar
    } else {
        Mode::Differential
    };

    match mode {
        Mode::Individual | Mode::Differential => {
            let (c1, c2) = if mode == Mode::Individual {
                (
                    [ex4((hi >> 28) & 15), ex4((hi >> 20) & 15), ex4((hi >> 12) & 15)],
                    [ex4((hi >> 24) & 15), ex4((hi >> 16) & 15), ex4((hi >> 8) & 15)],
                )
            } else {
                (
                    [ex5(r5), ex5(g5), ex5(b5)],
                    [ex5(r5 + dr), ex5(g5 + dg), ex5(b5 + db)],
                )
            };
            let t1 = ((hi >> 5) & 7) as usize;
            let t2 = ((hi >> 2) & 7) as usize;
            for y in 0..4 {
                for x in 0..4 {
                    let second = if flip == 0 { x >= 2 } else { y >= 2 };
                    let (base, t) = if second { (c2, t2) } else { (c1, t1) };
                    let s = sel(pidx(x, y));
                    let [a, bg] = ETC1_MOD[t];
                    if opaque {
                        let m = match s {
                            0 => a,
                            1 => bg,
                            2 => -a,
                            _ => -bg,
                        };
                        put(x, y, [base[0] + m, base[1] + m, base[2] + m], false);
                    } else {
                        // Punchthrough, opaque bit 0: 0, +large, transparent, -large.
                        let m = match s {
                            0 => 0,
                            1 => bg,
                            2 => {
                                put(x, y, [0; 3], true);
                                continue;
                            }
                            _ => -bg,
                        };
                        put(x, y, [base[0] + m, base[1] + m, base[2] + m], false);
                    }
                }
            }
        }
        Mode::T => {
            let r0 = (((hi >> 27) & 3) << 2) | ((hi >> 24) & 3);
            let c0 = [ex4(r0), ex4((hi >> 20) & 15), ex4((hi >> 16) & 15)];
            let c1 = [ex4((hi >> 12) & 15), ex4((hi >> 8) & 15), ex4((hi >> 4) & 15)];
            let d = DIST[((((hi >> 2) & 3) << 1) | (hi & 1)) as usize];
            let paint = [
                c0,
                [c1[0] + d, c1[1] + d, c1[2] + d],
                c1,
                [c1[0] - d, c1[1] - d, c1[2] - d],
            ];
            for y in 0..4 {
                for x in 0..4 {
                    let s = sel(pidx(x, y));
                    put(x, y, paint[s], !opaque && s == 2);
                }
            }
        }
        Mode::H => {
            let r0 = (hi >> 27) & 15;
            let g0 = (((hi >> 24) & 7) << 1) | ((hi >> 20) & 1);
            let b0 = (((hi >> 19) & 1) << 3) | (((hi >> 16) & 3) << 1) | ((hi >> 15) & 1);
            let r1 = (hi >> 11) & 15;
            let g1 = (((hi >> 8) & 7) << 1) | ((hi >> 7) & 1);
            let b1 = (hi >> 3) & 15;
            let key0 = (r0 << 8) | (g0 << 4) | b0;
            let key1 = (r1 << 8) | (g1 << 4) | b1;
            let mut di = ((((hi >> 2) & 1) << 2) | ((hi & 1) << 1)) as usize;
            if key0 >= key1 {
                di |= 1;
            }
            let d = DIST[di];
            let c0 = [ex4(r0), ex4(g0), ex4(b0)];
            let c1 = [ex4(r1), ex4(g1), ex4(b1)];
            let paint = [
                [c0[0] + d, c0[1] + d, c0[2] + d],
                [c0[0] - d, c0[1] - d, c0[2] - d],
                [c1[0] + d, c1[1] + d, c1[2] + d],
                [c1[0] - d, c1[1] - d, c1[2] - d],
            ];
            for y in 0..4 {
                for x in 0..4 {
                    let s = sel(pidx(x, y));
                    put(x, y, paint[s], !opaque && s == 2);
                }
            }
        }
        Mode::Planar => {
            let ro = ((hi >> 25) & 63) as i32;
            let go = ((((hi >> 24) & 1) << 6) | ((hi >> 17) & 63)) as i32;
            let bo = ((((hi >> 16) & 1) << 5) | (((hi >> 11) & 3) << 3) | (((hi >> 8) & 3) << 1) | ((hi >> 7) & 1)) as i32;
            let rh = ((((hi >> 2) & 31) << 1) | (hi & 1)) as i32;
            let gh = ((lo >> 25) & 127) as i32;
            let bh = ((lo >> 19) & 63) as i32;
            let rv = ((lo >> 13) & 63) as i32;
            let gv = ((lo >> 6) & 127) as i32;
            let bv = (lo & 63) as i32;
            let (ro, go, bo) = (ex6(ro), ex7(go), ex6(bo));
            let (rh, gh, bh) = (ex6(rh), ex7(gh), ex6(bh));
            let (rv, gv, bv) = (ex6(rv), ex7(gv), ex6(bv));
            for y in 0..4i32 {
                for x in 0..4i32 {
                    let r = (x * (rh - ro) + y * (rv - ro) + 4 * ro + 2) >> 2;
                    let g = (x * (gh - go) + y * (gv - go) + 4 * go + 2) >> 2;
                    let bl = (x * (bh - bo) + y * (bv - bo) + 4 * bo + 2) >> 2;
                    put(x as usize, y as usize, [r, g, bl], false);
                }
            }
        }
    }
    out
}

/// Decodes an EAC alpha block (8 bytes) to 16 alpha values, row-major.
fn decode_eac_alpha(b: &[u8]) -> [u8; 16] {
    let base = b[0] as i32;
    let mult = (b[1] >> 4) as i32;
    let table = (b[1] & 15) as usize;
    let mut bits: u64 = 0;
    for &x in &b[2..8] {
        bits = (bits << 8) | x as u64;
    }
    let mut out = [0u8; 16];
    for y in 0..4 {
        for x in 0..4 {
            let p = x * 4 + y;
            let s = ((bits >> (45 - 3 * p)) & 7) as usize;
            out[y * 4 + x] = clamp255(base + EAC_MOD[table][s] * mult);
        }
    }
    out
}

/// One 4x4 block (`block` is at least `block_bytes(kind)` long) to 16 RGBA texels,
/// row-major (index y*4+x).
pub fn decode_block(kind: u8, block: &[u8]) -> [u8; 64] {
    match kind {
        KIND_RGBA8_EAC => {
            let a = decode_eac_alpha(&block[0..8]);
            let mut px = decode_rgb(&block[8..16], false);
            for i in 0..16 {
                px[i * 4 + 3] = a[i];
            }
            px
        }
        KIND_RGB8_A1 => decode_rgb(&block[0..8], true),
        _ => decode_rgb(&block[0..8], false),
    }
}

/// A whole mip level to RGBA8 (w*h*4 bytes, top row first). Blocks beyond the end of `data`
/// decode as transparent black; texels outside the w x h image are dropped.
pub fn decode_level(kind: u8, w: u32, h: u32, data: &[u8]) -> Vec<u8> {
    let (w, h) = (w as usize, h as usize);
    let bs = block_bytes(kind);
    let (bw, bh) = (w.div_ceil(4), h.div_ceil(4));
    let mut out = vec![0u8; w * h * 4];
    for by in 0..bh {
        for bx in 0..bw {
            let o = (by * bw + bx) * bs;
            let Some(blk) = data.get(o..o + bs) else { continue };
            let px = decode_block(kind, blk);
            for y in 0..4 {
                let yy = by * 4 + y;
                if yy >= h {
                    break;
                }
                for x in 0..4 {
                    let xx = bx * 4 + x;
                    if xx >= w {
                        break;
                    }
                    let d = (yy * w + xx) * 4;
                    out[d..d + 4].copy_from_slice(&px[(y * 4 + x) * 4..(y * 4 + x) * 4 + 4]);
                }
            }
        }
    }
    out
}
