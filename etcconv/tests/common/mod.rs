//! Synthetic textures and a small DXT encoder / DDS writer for the tests (not shipped).
#![allow(dead_code)]

pub struct Rng(pub u64);
impl Rng {
    pub fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as u32
    }
    pub fn f(&mut self) -> f32 {
        (self.next() & 0xFFFF) as f32 / 65536.0
    }
}

/// RGBA image patterns: 0 smooth gradients, 1 noise, 2 edges/shapes, 3 checker, 4 "photo-like"
/// (sum of sines + noise), 5 flat, 6 alpha-cutout leaf.
pub fn pattern(kind: u32, w: usize, h: usize, seed: u64) -> Vec<u8> {
    let mut rng = Rng(seed.wrapping_mul(0x9E3779B97F4A7C15) | 1);
    let mut img = vec![255u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
            let o = (y * w + x) * 4;
            let rgba: [f32; 4] = match kind {
                0 => [fx * 255.0, fy * 255.0, (1.0 - fx * fy) * 200.0 + 20.0, 255.0],
                1 => [rng.f() * 255.0, rng.f() * 255.0, rng.f() * 255.0, 255.0],
                2 => {
                    let c = ((fx - 0.5).powi(2) + (fy - 0.5).powi(2)).sqrt() < 0.3;
                    let s = (fx * 7.0 + fy * 3.0).fract() < 0.5;
                    if c {
                        [220.0, 40.0, 30.0, 255.0]
                    } else if s {
                        [30.0, 90.0, 200.0, 255.0]
                    } else {
                        [240.0, 230.0, 60.0, 255.0]
                    }
                }
                3 => {
                    if (x / 3 + y / 3) % 2 == 0 {
                        [250.0, 250.0, 250.0, 255.0]
                    } else {
                        [10.0, 10.0, 10.0, 255.0]
                    }
                }
                4 => {
                    let v = 128.0
                        + 50.0 * (fx * 18.0).sin() * (fy * 11.0).cos()
                        + 30.0 * (fx * 47.0 + fy * 23.0).sin()
                        + 10.0 * (rng.f() - 0.5);
                    [v + 30.0 * (fy * 5.0).sin(), v, v - 40.0 * (fx * 6.0).cos(), 255.0]
                }
                5 => [90.0, 140.0, 60.0, 255.0],
                _ => {
                    let d = ((fx - 0.5).powi(2) + (fy - 0.5).powi(2)).sqrt();
                    let a = if d < 0.35 { 255.0 } else { 0.0 };
                    [40.0 + 100.0 * fy, 120.0 + 80.0 * fx, 30.0, a]
                }
            };
            for c in 0..4 {
                img[o + c] = rgba[c].clamp(0.0, 255.0) as u8;
            }
        }
    }
    img
}

fn to565(c: [i32; 3]) -> u16 {
    let r = (c[0] * 31 + 127) / 255;
    let g = (c[1] * 63 + 127) / 255;
    let b = (c[2] * 31 + 127) / 255;
    ((r << 11) | (g << 5) | b) as u16
}
fn from565(c: u16) -> [i32; 3] {
    let r = ((c >> 11) & 31) as i32;
    let g = ((c >> 5) & 63) as i32;
    let b = (c & 31) as i32;
    [(r << 3) | (r >> 2), (g << 2) | (g >> 4), (b << 3) | (b >> 2)]
}

/// BC1 block from 16 RGBA texels (row-major). `allow_alpha`: texels with alpha < 128 use the
/// transparent index (3-colour mode).
pub fn bc1_block(px: &[[u8; 4]; 16], allow_alpha: bool) -> [u8; 8] {
    let opaque: Vec<usize> = (0..16).filter(|&i| !(allow_alpha && px[i][3] < 128)).collect();
    let any_t = opaque.len() < 16;
    let (mut lo, mut hi) = ([255i32; 3], [0i32; 3]);
    for &i in &opaque {
        for c in 0..3 {
            lo[c] = lo[c].min(px[i][c] as i32);
            hi[c] = hi[c].max(px[i][c] as i32);
        }
    }
    if opaque.is_empty() {
        lo = [0; 3];
        hi = [0; 3];
    }
    // pull the endpoints in a little
    let mut c0 = to565([hi[0] - (hi[0] - lo[0]) / 16, hi[1] - (hi[1] - lo[1]) / 16, hi[2] - (hi[2] - lo[2]) / 16]);
    let mut c1 = to565([lo[0] + (hi[0] - lo[0]) / 16, lo[1] + (hi[1] - lo[1]) / 16, lo[2] + (hi[2] - lo[2]) / 16]);
    if any_t {
        if c0 > c1 {
            std::mem::swap(&mut c0, &mut c1);
        }
    } else if c0 < c1 {
        std::mem::swap(&mut c0, &mut c1);
    }
    let (a, z) = (from565(c0), from565(c1));
    let mut pal = [a, z, [0; 3], [0; 3]];
    let four = c0 > c1;
    for k in 0..3 {
        if four {
            pal[2][k] = (2 * a[k] + z[k]) / 3;
            pal[3][k] = (a[k] + 2 * z[k]) / 3;
        } else {
            pal[2][k] = (a[k] + z[k]) / 2;
        }
    }
    let mut idx = 0u32;
    for i in 0..16 {
        let s = if allow_alpha && px[i][3] < 128 && !four {
            3
        } else {
            let mut bs = 0;
            let mut bd = i32::MAX;
            for k in 0..(if four { 4 } else { 3 }) {
                let d: i32 = (0..3).map(|c| (px[i][c] as i32 - pal[k][c]).pow(2)).sum();
                if d < bd {
                    bd = d;
                    bs = k;
                }
            }
            bs as u32
        };
        idx |= s << (2 * i);
    }
    let mut b = [0u8; 8];
    b[0..2].copy_from_slice(&c0.to_le_bytes());
    b[2..4].copy_from_slice(&c1.to_le_bytes());
    b[4..8].copy_from_slice(&idx.to_le_bytes());
    b
}

pub fn bc3_alpha(a: &[u8; 16]) -> [u8; 8] {
    let (mn, mx) = (*a.iter().min().unwrap() as u32, *a.iter().max().unwrap() as u32);
    let (a0, a1) = if mx == mn { (mx.max(1), mn.min(mx.saturating_sub(1))) } else { (mx, mn) };
    let (a0, a1) = if a0 > a1 { (a0, a1) } else { (a0 + 1, a1) };
    let pal: Vec<u32> = (0..8)
        .map(|k| match k {
            0 => a0,
            1 => a1,
            k => ((8 - k as u32) * a0 + (k as u32 - 1) * a1) / 7,
        })
        .collect();
    let mut bits = 0u64;
    for i in 0..16 {
        let v = a[i] as i32;
        let s = (0..8).min_by_key(|&k| (pal[k] as i32 - v).abs()).unwrap() as u64;
        bits |= s << (3 * i);
    }
    let mut b = [0u8; 8];
    b[0] = a0 as u8;
    b[1] = a1 as u8;
    for k in 0..6 {
        b[2 + k] = (bits >> (8 * k)) as u8;
    }
    b
}

pub fn bc2_alpha(a: &[u8; 16]) -> [u8; 8] {
    let mut b = [0u8; 8];
    for i in 0..16 {
        let n = (a[i] as u32 * 15 + 127) / 255;
        b[i / 2] |= (n as u8) << (4 * (i % 2));
    }
    b
}

/// DXT block data of one level.
pub fn compress_level(fourcc: &[u8; 4], rgba: &[u8], w: usize, h: usize) -> Vec<u8> {
    let (bw, bh) = (w.div_ceil(4), h.div_ceil(4));
    let mut out = Vec::new();
    for by in 0..bh {
        for bx in 0..bw {
            let mut px = [[0u8; 4]; 16];
            for y in 0..4 {
                for x in 0..4 {
                    let (sx, sy) = ((bx * 4 + x).min(w - 1), (by * 4 + y).min(h - 1));
                    px[y * 4 + x].copy_from_slice(&rgba[(sy * w + sx) * 4..(sy * w + sx) * 4 + 4]);
                }
            }
            match fourcc {
                b"DXT1" => out.extend_from_slice(&bc1_block(&px, true)),
                b"DXT3" => {
                    let a: [u8; 16] = std::array::from_fn(|i| px[i][3]);
                    out.extend_from_slice(&bc2_alpha(&a));
                    out.extend_from_slice(&bc1_block(&px, false));
                }
                _ => {
                    let a: [u8; 16] = std::array::from_fn(|i| px[i][3]);
                    out.extend_from_slice(&bc3_alpha(&a));
                    out.extend_from_slice(&bc1_block(&px, false));
                }
            }
        }
    }
    out
}

pub fn halve(rgba: &[u8], w: usize, h: usize) -> (Vec<u8>, usize, usize) {
    let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
    let mut o = vec![0u8; nw * nh * 4];
    for y in 0..nh {
        for x in 0..nw {
            for c in 0..4 {
                let mut s = 0u32;
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let (sx, sy) = ((x * 2 + dx).min(w - 1), (y * 2 + dy).min(h - 1));
                    s += rgba[(sy * w + sx) * 4 + c] as u32;
                }
                o[(y * nw + x) * 4 + c] = (s / 4) as u8;
            }
        }
    }
    (o, nw, nh)
}

/// A DDS file (128-byte header, DXT data of every mip level down to 1x1 when `mips`).
pub fn make_dds(fourcc: &[u8; 4], rgba: &[u8], w: usize, h: usize, mips: bool) -> Vec<u8> {
    let mut levels = vec![(rgba.to_vec(), w, h)];
    while mips && (levels.last().unwrap().1 > 1 || levels.last().unwrap().2 > 1) {
        let (r, lw, lh) = levels.last().unwrap();
        let n = halve(r, *lw, *lh);
        levels.push(n);
    }
    let mut data = Vec::new();
    for (r, lw, lh) in &levels {
        data.extend(compress_level(fourcc, r, *lw, *lh));
    }
    let mut hd = vec![0u8; 128];
    hd[0..4].copy_from_slice(b"DDS ");
    let put = |hd: &mut Vec<u8>, o: usize, v: u32| hd[o..o + 4].copy_from_slice(&v.to_le_bytes());
    put(&mut hd, 4, 124);
    put(&mut hd, 8, 0x1 | 0x2 | 0x4 | 0x1000 | 0x80000 | if mips { 0x20000 } else { 0 });
    put(&mut hd, 12, h as u32);
    put(&mut hd, 16, w as u32);
    let l0 = w.div_ceil(4) * h.div_ceil(4) * if fourcc == b"DXT1" { 8 } else { 16 };
    put(&mut hd, 20, l0 as u32);
    put(&mut hd, 28, levels.len() as u32);
    put(&mut hd, 76, 32);
    put(&mut hd, 80, 4);
    hd[84..88].copy_from_slice(fourcc);
    put(&mut hd, 108, 0x1000 | if mips { 0x400008 } else { 0 });
    hd.extend(data);
    hd
}
