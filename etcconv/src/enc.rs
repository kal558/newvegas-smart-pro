//! ETC2 block encoder (std only). RGB8 (individual / differential with both flips, T, H and
//! planar modes), RGB8 with punchthrough alpha, and EAC alpha for RGBA8.
//!
//! Pixels are `[i32; 3]` (RGB 0..255), row-major (index y*4+x). The error is the sum of squared
//! RGB differences over the active (opaque) texels, exactly what `etc2_decode` reproduces.

use crate::etc2_decode::{DIST, EAC_MOD, ETC1_MOD};

pub type Rgb = [i32; 3];

/// Encoder effort: 0 fast, 1 normal, 2 best.
#[derive(Clone, Copy, Debug)]
pub struct Eff {
    pub level: u8,
    iters: usize,
    top_tables: usize,
    refine: u8,
    th_iters: usize,
    th_neigh: bool,
    planar_full: bool,
    early: u32,
    alpha_all_mults: bool,
}

impl Eff {
    pub fn new(level: u8) -> Eff {
        match level {
            0 => Eff { level: 0, iters: 1, top_tables: 1, refine: 0, th_iters: 1, th_neigh: false, planar_full: false, early: 160, alpha_all_mults: false },
            1 => Eff { level: 1, iters: 2, top_tables: 2, refine: 1, th_iters: 2, th_neigh: false, planar_full: false, early: 100, alpha_all_mults: false },
            _ => Eff { level: 2, iters: 3, top_tables: 3, refine: 2, th_iters: 3, th_neigh: true, planar_full: true, early: 6, alpha_all_mults: true },
        }
    }
}

// ---------------------------------------------------------------------------------------
// quantisation tables

const fn expand_bits(bits: u32, q: i32) -> i32 {
    match bits {
        4 => q * 17,
        5 => (q << 3) | (q >> 2),
        6 => (q << 2) | (q >> 4),
        _ => (q << 1) | (q >> 6),
    }
}

/// Nearest code (of `bits` bits) for every 8-bit value.
const fn make_q(bits: u32) -> [u8; 256] {
    let n = 1i32 << bits;
    let mut t = [0u8; 256];
    let mut v = 0i32;
    while v < 256 {
        let mut best = 0i32;
        let mut bd = i32::MAX;
        let mut q = 0;
        while q < n {
            let d = expand_bits(bits, q) - v;
            let d = if d < 0 { -d } else { d };
            if d < bd {
                bd = d;
                best = q;
            }
            q += 1;
        }
        t[v as usize] = best as u8;
        v += 1;
    }
    t
}

static Q4: [u8; 256] = make_q(4);
static Q5: [u8; 256] = make_q(5);
static Q6: [u8; 256] = make_q(6);
static Q7: [u8; 256] = make_q(7);

fn lut(bits: u32) -> &'static [u8; 256] {
    match bits {
        4 => &Q4,
        5 => &Q5,
        6 => &Q6,
        _ => &Q7,
    }
}

#[inline]
fn cl(v: i32) -> i32 {
    v.clamp(0, 255)
}

#[inline]
fn d2(a: &Rgb, b: &Rgb) -> u32 {
    let x = a[0] - b[0];
    let y = a[1] - b[1];
    let z = a[2] - b[2];
    (x * x + y * y + z * z) as u32
}

// ---------------------------------------------------------------------------------------
// block assembly helpers

/// Selector bits for 16 texels (row-major index, selector 0..3) -> low word.
fn pack_selectors(sel: &[u8; 16]) -> u32 {
    let mut lo = 0u32;
    for i in 0..16 {
        let p = (i & 3) * 4 + (i >> 2);
        let s = sel[i] as u32;
        lo |= ((s >> 1) & 1) << (16 + p);
        lo |= (s & 1) << p;
    }
    lo
}

#[derive(Clone, Copy)]
struct Best {
    err: u32,
    hi: u32,
    lo: u32,
}

// ---------------------------------------------------------------------------------------
// ETC1-style sub-block fits (individual / differential)

const HALF_IDX: [[usize; 8]; 4] = [
    [0, 1, 4, 5, 8, 9, 12, 13],  // left   (flip 0, first)
    [2, 3, 6, 7, 10, 11, 14, 15], // right  (flip 0, second)
    [0, 1, 2, 3, 4, 5, 6, 7],    // top    (flip 1, first)
    [8, 9, 10, 11, 12, 13, 14, 15], // bottom (flip 1, second)
];

#[derive(Clone, Copy)]
struct Half {
    err: u32,
    q: [i32; 3],
    table: usize,
    sel: [u8; 8],
}

impl Half {
    fn empty() -> Half {
        Half { err: 0, q: [0; 3], table: 0, sel: [0; 8] }
    }
}

struct HalfPts {
    n: usize,
    pts: [Rgb; 8],
    pos: [u8; 8],
}

fn half_pts(px: &[Rgb; 16], active: u16, idx: &[usize; 8]) -> HalfPts {
    let mut h = HalfPts { n: 0, pts: [[0; 3]; 8], pos: [0; 8] };
    for &i in idx {
        if active >> i & 1 == 1 {
            h.pts[h.n] = px[i];
            h.pos[h.n] = i as u8;
            h.n += 1;
        }
    }
    h
}

#[inline]
fn modifiers(t: usize, opaque0: bool) -> [i32; 4] {
    let [a, b] = ETC1_MOD[t];
    if opaque0 {
        [0, b, 0, -b]
    } else {
        [a, b, -a, -b]
    }
}

/// Nearest modifier index for a texel whose summed channel offset from the base is `s`.
/// Minimises |3m - s| (the intensity-only error); selector 2 is never used when opaque0.
#[inline]
fn pick_1d(s: i32, t: usize, opaque0: bool) -> (usize, i32) {
    let m = modifiers(t, opaque0);
    let mut bi = 0;
    let mut bd = (3 * m[0] - s).abs();
    for k in 1..4 {
        if opaque0 && k == 2 {
            continue;
        }
        let d = (3 * m[k] - s).abs();
        if d < bd {
            bd = d;
            bi = k;
        }
    }
    (bi, m[bi])
}

fn eval_exact(pts: &[Rgb], b8: [i32; 3], t: usize, opaque0: bool) -> (u32, [u8; 8]) {
    let m = modifiers(t, opaque0);
    let mut pal = [[0i32; 3]; 4];
    for k in 0..4 {
        for c in 0..3 {
            pal[k][c] = cl(b8[c] + m[k]);
        }
    }
    let mut err = 0u32;
    let mut sel = [0u8; 8];
    for (j, p) in pts.iter().enumerate() {
        let mut bd = u32::MAX;
        let mut bk = 0;
        for k in 0..4 {
            if opaque0 && k == 2 {
                continue;
            }
            let d = d2(p, &pal[k]);
            if d < bd {
                bd = d;
                bk = k;
            }
        }
        err += bd;
        sel[j] = bk as u8;
    }
    (err, sel)
}

fn fit_half(pts: &[Rgb], bits: u32, opaque0: bool, lim: Option<([i32; 3], [i32; 3])>, eff: &Eff) -> Half {
    let n = pts.len();
    if n == 0 {
        return Half::empty();
    }
    let ni = n as i32;
    let mut sum = [0i32; 3];
    for p in pts {
        for c in 0..3 {
            sum[c] += p[c];
        }
    }
    let table = lut(bits);
    let qz = |v: i32, c: usize| -> i32 {
        let mut q = table[v.clamp(0, 255) as usize] as i32;
        if let Some((lo, hi)) = lim {
            q = q.clamp(lo[c], hi[c]);
        }
        q
    };
    let ex = |q: [i32; 3]| -> [i32; 3] { [expand_bits(bits, q[0]), expand_bits(bits, q[1]), expand_bits(bits, q[2])] };
    let mean = [(sum[0] * 2 + ni) / (2 * ni), (sum[1] * 2 + ni) / (2 * ni), (sum[2] * 2 + ni) / (2 * ni)];

    // Per table: refine the base by the least-squares update, rank by the intensity-model error.
    let mut cands: [(i64, usize, [i32; 3]); 8] = [(i64::MAX, 0, [0; 3]); 8];
    for t in 0..8 {
        let mut q = [qz(mean[0], 0), qz(mean[1], 1), qz(mean[2], 2)];
        for _ in 0..eff.iters {
            let b8 = ex(q);
            let mut mu = 0;
            for p in pts {
                let s = p[0] + p[1] + p[2] - b8[0] - b8[1] - b8[2];
                mu += pick_1d(s, t, opaque0).1;
            }
            let nq = [
                qz((sum[0] * 2 - 2 * mu + ni) / (2 * ni), 0),
                qz((sum[1] * 2 - 2 * mu + ni) / (2 * ni), 1),
                qz((sum[2] * 2 - 2 * mu + ni) / (2 * ni), 2),
            ];
            if nq == q {
                break;
            }
            q = nq;
        }
        // model error at the final base
        let b8 = ex(q);
        let mut e: i64 = 0;
        for p in pts {
            let u = [p[0] - b8[0], p[1] - b8[1], p[2] - b8[2]];
            let s = u[0] + u[1] + u[2];
            let (_, m) = pick_1d(s, t, opaque0);
            // |u|^2 - 2 m s + 3 m^2
            e += (u[0] * u[0] + u[1] * u[1] + u[2] * u[2] - 2 * m * s + 3 * m * m) as i64;
        }
        cands[t] = (e, t, q);
    }
    cands.sort_unstable_by_key(|c| c.0);

    let mut best = Half { err: u32::MAX, q: [0; 3], table: 0, sel: [0; 8] };
    for &(_, t, q) in cands.iter().take(eff.top_tables) {
        let (err, sel) = eval_exact(pts, ex(q), t, opaque0);
        if err < best.err {
            best = Half { err, q, table: t, sel };
        }
    }

    if eff.refine > 0 && best.err > 0 {
        let maxq = (1 << bits) - 1;
        let try_q = |best: &mut Half, q: [i32; 3], t: usize| {
            for c in 0..3 {
                if q[c] < 0 || q[c] > maxq {
                    return;
                }
                if let Some((lo, hi)) = lim {
                    if q[c] < lo[c] || q[c] > hi[c] {
                        return;
                    }
                }
            }
            let (err, sel) = eval_exact(pts, ex(q), t, opaque0);
            if err < best.err {
                *best = Half { err, q, table: t, sel };
            }
        };
        let mut improved = true;
        let mut rounds = 0;
        while improved && rounds < 2 {
            improved = false;
            rounds += 1;
            let before = best.err;
            let q0 = best.q;
            let t0 = best.table;
            for c in 0..3 {
                for dlt in [-1, 1] {
                    let mut q = q0;
                    q[c] += dlt;
                    try_q(&mut best, q, t0);
                }
            }
            for dlt in [-1, 1] {
                try_q(&mut best, [q0[0] + dlt, q0[1] + dlt, q0[2] + dlt], t0);
            }
            if eff.refine > 1 {
                for tt in [t0.wrapping_sub(1), t0 + 1] {
                    if tt < 8 {
                        try_q(&mut best, q0, tt);
                        for dlt in [-1, 1] {
                            try_q(&mut best, [q0[0] + dlt, q0[1] + dlt, q0[2] + dlt], tt);
                        }
                    }
                }
                for dlt in [-2, 2] {
                    try_q(&mut best, [q0[0] + dlt, q0[1] + dlt, q0[2] + dlt], t0);
                }
            }
            if best.err < before {
                improved = true;
            }
        }
    }
    best
}

/// Differential pair under the delta constraint (each channel difference in -4..=3).
fn diff_pair(a: &HalfPts, b: &HalfPts, fa: Half, fb: Half, opaque0: bool, eff: &Eff) -> (Half, Half) {
    if a.n == 0 && b.n == 0 {
        return (fa, fb);
    }
    if a.n == 0 {
        return (Half { q: fb.q, ..fa }, fb);
    }
    if b.n == 0 {
        return (fa, Half { q: fa.q, ..fb });
    }
    let ok = (0..3).all(|c| (-4..=3).contains(&(fb.q[c] - fa.q[c])));
    if ok {
        return (fa, fb);
    }
    // second base within [-4, +3] of the first; first within [-3, +4] of the second
    let range = |q: [i32; 3], lo: i32, hi: i32| -> ([i32; 3], [i32; 3]) {
        (
            [(q[0] + lo).max(0), (q[1] + lo).max(0), (q[2] + lo).max(0)],
            [(q[0] + hi).min(31), (q[1] + hi).min(31), (q[2] + hi).min(31)],
        )
    };
    let fb2 = fit_half(&b.pts[..b.n], 5, opaque0, Some(range(fa.q, -4, 3)), eff);
    let fa2 = fit_half(&a.pts[..a.n], 5, opaque0, Some(range(fb.q, -3, 4)), eff);
    if fa.err + fb2.err <= fa2.err + fb.err {
        (fa, fb2)
    } else {
        (fa2, fb)
    }
}

fn build_etc1(flip: u32, individual: bool, ha: &Half, hb: &Half, pa: &HalfPts, pb: &HalfPts, opaque0: bool, trans: u16, punch: bool) -> (u32, u32) {
    let mut sel = [0u8; 16];
    if opaque0 {
        for i in 0..16 {
            if trans >> i & 1 == 1 {
                sel[i] = 2;
            }
        }
    }
    for j in 0..pa.n {
        sel[pa.pos[j] as usize] = ha.sel[j];
    }
    for j in 0..pb.n {
        sel[pb.pos[j] as usize] = hb.sel[j];
    }
    let lo = pack_selectors(&sel);
    let (t1, t2) = (ha.table as u32, hb.table as u32);
    let hi = if individual {
        ((ha.q[0] as u32) << 28)
            | ((hb.q[0] as u32) << 24)
            | ((ha.q[1] as u32) << 20)
            | ((hb.q[1] as u32) << 16)
            | ((ha.q[2] as u32) << 12)
            | ((hb.q[2] as u32) << 8)
            | (t1 << 5)
            | (t2 << 2)
            | flip
    } else {
        let d = |c: usize| ((hb.q[c] - ha.q[c]) & 7) as u32;
        let diffbit: u32 = if punch { (!opaque0) as u32 } else { 1 };
        ((ha.q[0] as u32) << 27)
            | (d(0) << 24)
            | ((ha.q[1] as u32) << 19)
            | (d(1) << 16)
            | ((ha.q[2] as u32) << 11)
            | (d(2) << 8)
            | (t1 << 5)
            | (t2 << 2)
            | (diffbit << 1)
            | flip
    };
    (hi, lo)
}

fn search_etc1(px: &[Rgb; 16], active: u16, punch: bool, opaque0: bool, eff: &Eff, best: &mut Best) {
    let trans = !active;
    let hp = [
        half_pts(px, active, &HALF_IDX[0]),
        half_pts(px, active, &HALF_IDX[1]),
        half_pts(px, active, &HALF_IDX[2]),
        half_pts(px, active, &HALF_IDX[3]),
    ];
    let allow_indiv = !punch;
    let f5: [Half; 4] = std::array::from_fn(|i| fit_half(&hp[i].pts[..hp[i].n], 5, opaque0, None, eff));
    for flip in 0..2usize {
        let (a, b) = (flip * 2, flip * 2 + 1);
        let (ha, hb) = diff_pair(&hp[a], &hp[b], f5[a], f5[b], opaque0, eff);
        let err = ha.err + hb.err;
        if err < best.err {
            let (hi, lo) = build_etc1(flip as u32, false, &ha, &hb, &hp[a], &hp[b], opaque0, trans, punch);
            *best = Best { err, hi, lo };
        }
        if allow_indiv {
            let ia = fit_half(&hp[a].pts[..hp[a].n], 4, false, None, eff);
            let ib = fit_half(&hp[b].pts[..hp[b].n], 4, false, None, eff);
            let err = ia.err + ib.err;
            if err < best.err {
                let (hi, lo) = build_etc1(flip as u32, true, &ia, &ib, &hp[a], &hp[b], false, trans, punch);
                *best = Best { err, hi, lo };
            }
        }
        if best.err == 0 {
            return;
        }
    }
}

// ---------------------------------------------------------------------------------------
// planar

fn planar_eval(v: &[i32; 16], o: i32, h: i32, vv: i32) -> u32 {
    let mut e = 0i32;
    for y in 0..4i32 {
        for x in 0..4i32 {
            let p = cl((x * (h - o) + y * (vv - o) + 4 * o + 2) >> 2);
            let d = p - v[(y * 4 + x) as usize];
            e += d * d;
        }
    }
    e as u32
}

/// One channel: codes (o, h, v) and error.
fn planar_channel(v: &[i32; 16], bits: u32, eff: &Eff) -> ([i32; 3], u32) {
    let mut mean = 0f32;
    for &x in v {
        mean += x as f32;
    }
    mean /= 16.0;
    let (mut sx, mut sy) = (0f32, 0f32);
    for y in 0..4 {
        for x in 0..4 {
            let d = v[y * 4 + x] as f32 - mean;
            sx += (x as f32 - 1.5) * d;
            sy += (y as f32 - 1.5) * d;
        }
    }
    let (b, c) = (sx / 20.0, sy / 20.0);
    let a0 = mean - 1.5 * b - 1.5 * c;
    let t = lut(bits);
    let code = |f: f32| -> i32 { t[(f.round() as i32).clamp(0, 255) as usize] as i32 };
    let mut q = [code(a0), code(a0 + 4.0 * b), code(a0 + 4.0 * c)];
    let maxq = (1 << bits) - 1;
    let ex = |q: &[i32; 3]| (expand_bits(bits, q[0]), expand_bits(bits, q[1]), expand_bits(bits, q[2]));
    let ev = |q: &[i32; 3]| {
        let (o, h, vv) = ex(q);
        planar_eval(v, o, h, vv)
    };
    let mut err = ev(&q);
    if eff.planar_full {
        let base = q;
        for dh in -2..=2 {
            for dv in -2..=2 {
                for dop in -2..=2 {
                    let n = [base[0] + dop, base[1] + dh, base[2] + dv];
                    if n.iter().any(|&z| z < 0 || z > maxq) {
                        continue;
                    }
                    let e = ev(&n);
                    if e < err {
                        err = e;
                        q = n;
                    }
                }
            }
        }
    }
    for _ in 0..4 {
        let mut improved = false;
        for k in 0..3 {
            for dlt in [-1, 1] {
                let mut n = q;
                n[k] += dlt;
                if n[k] < 0 || n[k] > maxq {
                    continue;
                }
                let e = ev(&n);
                if e < err {
                    err = e;
                    q = n;
                    improved = true;
                }
            }
        }
        if !improved || err == 0 {
            break;
        }
    }
    (q, err)
}

fn search_planar(px: &[Rgb; 16], eff: &Eff, best: &mut Best) {
    let mut total = 0u32;
    let mut codes = [[0i32; 3]; 3];
    for c in 0..3 {
        let v: [i32; 16] = std::array::from_fn(|i| px[i][c]);
        let bits = if c == 1 { 7 } else { 6 };
        let (q, e) = planar_channel(&v, bits, eff);
        codes[c] = q;
        total += e;
    }
    if total >= best.err {
        return;
    }
    let (ro, rh, rv) = (codes[0][0] as u32, codes[0][1] as u32, codes[0][2] as u32);
    let (go, gh, gv) = (codes[1][0] as u32, codes[1][1] as u32, codes[1][2] as u32);
    let (bo, bh, bv) = (codes[2][0] as u32, codes[2][1] as u32, codes[2][2] as u32);
    let mut hi: u32 = 0;
    hi |= ro << 25;
    hi |= ((go >> 6) & 1) << 24;
    hi |= (go & 63) << 17;
    hi |= ((bo >> 5) & 1) << 16;
    hi |= ((bo >> 3) & 3) << 11;
    hi |= ((bo >> 1) & 3) << 8;
    hi |= (bo & 1) << 7;
    hi |= ((rh >> 1) & 31) << 2;
    hi |= rh & 1;
    hi |= 2; // diff bit (opaque bit in the punchthrough format)
    hi |= ((ro >> 1) & 1) << 31; // keep R + dR in range
    hi |= ((go >> 1) & 1) << 23; // keep G + dG in range
    let (h, l) = ((bo >> 3) & 3, (bo >> 1) & 3);
    if h + l >= 4 {
        hi |= 7 << 13; // B overflows upwards (top bits 111, delta sign 0)
    } else {
        hi |= 1 << 10; // B overflows downwards (top bits 000, delta sign 1)
    }
    let lo = (gh << 25) | (bh << 19) | (rv << 13) | (gv << 6) | bv;
    *best = Best { err: total, hi, lo };
}

// ---------------------------------------------------------------------------------------
// T and H modes

struct Act {
    n: usize,
    pos: [u8; 16],
    px: [Rgb; 16],
}

fn eval_paints(a: &Act, paints: &[Rgb; 4], excl2: bool) -> (u32, [u8; 16]) {
    let mut err = 0;
    let mut sel = [0u8; 16];
    for j in 0..a.n {
        let mut bd = u32::MAX;
        let mut bk = 0;
        for k in 0..4 {
            if excl2 && k == 2 {
                continue;
            }
            let d = d2(&a.px[j], &paints[k]);
            if d < bd {
                bd = d;
                bk = k;
            }
        }
        err += bd;
        sel[j] = bk as u8;
    }
    (err, sel)
}

fn code4(m: Rgb) -> [i32; 3] {
    [Q4[cl(m[0]) as usize] as i32, Q4[cl(m[1]) as usize] as i32, Q4[cl(m[2]) as usize] as i32]
}

fn up(c: [i32; 3]) -> Rgb {
    [c[0] * 17, c[1] * 17, c[2] * 17]
}

fn shifted(c: Rgb, d: i32) -> Rgb {
    [cl(c[0] + d), cl(c[1] + d), cl(c[2] + d)]
}

fn t_paints(c0: [i32; 3], c1: [i32; 3], di: usize) -> [Rgb; 4] {
    let (a, b) = (up(c0), up(c1));
    let d = DIST[di];
    [a, shifted(b, d), b, shifted(b, -d)]
}

fn h_paints(c0: [i32; 3], c1: [i32; 3], di: usize) -> [Rgb; 4] {
    let (a, b) = (up(c0), up(c1));
    let d = DIST[di];
    [shifted(a, d), shifted(a, -d), shifted(b, d), shifted(b, -d)]
}

fn finish_sel(a: &Act, sel: &[u8; 16], opaque0: bool, trans: u16) -> [u8; 16] {
    let mut out = [0u8; 16];
    if opaque0 {
        for i in 0..16 {
            if trans >> i & 1 == 1 {
                out[i] = 2;
            }
        }
    }
    for j in 0..a.n {
        out[a.pos[j] as usize] = sel[j];
    }
    out
}

fn emit_t(c0: [i32; 3], c1: [i32; 3], di: usize, sel16: &[u8; 16], punch: bool, opaque0: bool) -> (u32, u32) {
    let (r0, g0, b0) = (c0[0] as u32, c0[1] as u32, c0[2] as u32);
    let (r1, g1, b1) = (c1[0] as u32, c1[1] as u32, c1[2] as u32);
    let (da, db) = (((di >> 1) & 3) as u32, (di & 1) as u32);
    let (h, l) = ((r0 >> 2) & 3, r0 & 3);
    let mut hi = (h << 27) | (l << 24) | (g0 << 20) | (b0 << 16) | (r1 << 12) | (g1 << 8) | (b1 << 4) | (da << 2) | db;
    let opaque_bit: u32 = if punch { (!opaque0) as u32 } else { 1 };
    hi |= opaque_bit << 1;
    if h + l >= 4 {
        hi |= 7 << 29; // R overflows upwards
    } else {
        hi |= 1 << 26; // R overflows downwards
    }
    (hi, pack_selectors(sel16))
}

fn emit_h(c0: [i32; 3], c1: [i32; 3], di: usize, sel16: &[u8; 16], punch: bool, opaque0: bool) -> (u32, u32) {
    let (r0, g0, b0) = (c0[0] as u32, c0[1] as u32, c0[2] as u32);
    let (r1, g1, b1) = (c1[0] as u32, c1[1] as u32, c1[2] as u32);
    let (da, db) = (((di >> 2) & 1) as u32, ((di >> 1) & 1) as u32);
    let mut hi = (r0 << 27)
        | ((g0 >> 1) << 24)
        | ((g0 & 1) << 20)
        | (((b0 >> 3) & 1) << 19)
        | (((b0 >> 1) & 3) << 16)
        | ((b0 & 1) << 15)
        | (r1 << 11)
        | ((g1 >> 1) << 8)
        | ((g1 & 1) << 7)
        | (b1 << 3)
        | (da << 2)
        | db;
    let opaque_bit: u32 = if punch { (!opaque0) as u32 } else { 1 };
    hi |= opaque_bit << 1;
    hi |= ((g0 >> 3) & 1) << 31; // keep R + dR in range
    let (h, l) = (((g0 & 1) << 1) | ((b0 >> 3) & 1), (b0 >> 1) & 3);
    if h + l >= 4 {
        hi |= 7 << 21; // G overflows upwards (sign bit 0)
    } else {
        hi |= 1 << 18; // G overflows downwards
    }
    (hi, pack_selectors(sel16))
}

fn key12(c: [i32; 3]) -> i32 {
    (c[0] << 8) | (c[1] << 4) | c[2]
}

fn search_th(px: &[Rgb; 16], active: u16, punch: bool, opaque0: bool, eff: &Eff, best: &mut Best) {
    let mut a = Act { n: 0, pos: [0; 16], px: [[0; 3]; 16] };
    for i in 0..16 {
        if active >> i & 1 == 1 {
            a.pos[a.n] = i as u8;
            a.px[a.n] = px[i];
            a.n += 1;
        }
    }
    if a.n < 2 {
        return;
    }
    let trans = !active;
    // two clusters: farthest from the mean, farthest from that, then a few 2-means rounds
    let mut mean = [0i32; 3];
    for j in 0..a.n {
        for c in 0..3 {
            mean[c] += a.px[j][c];
        }
    }
    for c in 0..3 {
        mean[c] = (mean[c] * 2 + a.n as i32) / (2 * a.n as i32);
    }
    let far = |from: &Rgb| -> usize {
        let mut bj = 0;
        let mut bd = 0;
        for j in 0..a.n {
            let d = d2(&a.px[j], from);
            if d > bd {
                bd = d;
                bj = j;
            }
        }
        bj
    };
    let j0 = far(&mean);
    let j1 = far(&a.px[j0]);
    let mut ca = a.px[j0];
    let mut cb = a.px[j1];
    if ca == cb {
        return;
    }
    let mut ma = 0u16;
    for _ in 0..4 {
        let (mut sa, mut sb, mut na, mut nb) = ([0i32; 3], [0i32; 3], 0i32, 0i32);
        let mut mask = 0u16;
        for j in 0..a.n {
            if d2(&a.px[j], &ca) <= d2(&a.px[j], &cb) {
                mask |= 1 << j;
                na += 1;
                for c in 0..3 {
                    sa[c] += a.px[j][c];
                }
            } else {
                nb += 1;
                for c in 0..3 {
                    sb[c] += a.px[j][c];
                }
            }
        }
        if na == 0 || nb == 0 {
            break;
        }
        let nca = [(sa[0] * 2 + na) / (2 * na), (sa[1] * 2 + na) / (2 * na), (sa[2] * 2 + na) / (2 * na)];
        let ncb = [(sb[0] * 2 + nb) / (2 * nb), (sb[1] * 2 + nb) / (2 * nb), (sb[2] * 2 + nb) / (2 * nb)];
        ma = mask;
        if nca == ca && ncb == cb {
            break;
        }
        ca = nca;
        cb = ncb;
    }
    let _ = ma;
    if ca == cb {
        return;
    }

    // T mode: single colour + grey-axis triple, both role assignments.
    for (single, line) in [(ca, cb), (cb, ca)] {
        let mut c0 = code4(single);
        let mut c1 = code4(line);
        let mut local_best = u32::MAX;
        for it in 0..eff.th_iters {
            let mut bd = (u32::MAX, 0usize, [0u8; 16]);
            for di in 0..8 {
                let (e, s) = eval_paints(&a, &t_paints(c0, c1, di), opaque0);
                if e < bd.0 {
                    bd = (e, di, s);
                }
            }
            if bd.0 < local_best {
                local_best = bd.0;
                if bd.0 < best.err {
                    let sel16 = finish_sel(&a, &bd.2, opaque0, trans);
                    let (hi, lo) = emit_t(c0, c1, bd.1, &sel16, punch, opaque0);
                    *best = Best { err: bd.0, hi, lo };
                }
            } else if it > 0 {
                break;
            }
            // least-squares update of the colours from the assignment
            let d = DIST[bd.1];
            let (mut s0, mut n0, mut s1, mut n1) = ([0i32; 3], 0i32, [0i32; 3], 0i32);
            for j in 0..a.n {
                match bd.2[j] {
                    0 => {
                        n0 += 1;
                        for c in 0..3 {
                            s0[c] += a.px[j][c];
                        }
                    }
                    k => {
                        let off = match k {
                            1 => d,
                            2 => 0,
                            _ => -d,
                        };
                        n1 += 1;
                        for c in 0..3 {
                            s1[c] += a.px[j][c] - off;
                        }
                    }
                }
            }
            let n0c = c0;
            let n1c = c1;
            if n0 > 0 {
                c0 = code4([(s0[0] * 2 + n0) / (2 * n0), (s0[1] * 2 + n0) / (2 * n0), (s0[2] * 2 + n0) / (2 * n0)]);
            }
            if n1 > 0 {
                c1 = code4([(s1[0] * 2 + n1) / (2 * n1), (s1[1] * 2 + n1) / (2 * n1), (s1[2] * 2 + n1) / (2 * n1)]);
            }
            if c0 == n0c && c1 == n1c {
                break;
            }
        }
        if eff.th_neigh && best.err > 0 {
            // neighbours of the best colours found for this role assignment
            // (searched through emit/err of the global best only if it improves)
            t_neighbours(&a, c0, c1, punch, opaque0, trans, best);
        }
    }

    // H mode: two colours, each with +/- distance.
    {
        let mut ha = code4(ca);
        let mut hb = code4(cb);
        let mut local_best = u32::MAX;
        for it in 0..eff.th_iters {
            let mut bd = (u32::MAX, 0usize, [0u8; 16], false);
            for ord in 0..2 {
                let (x, y) = if ord == 0 { (ha, hb) } else { (hb, ha) };
                let lsb = (key12(x) >= key12(y)) as usize;
                for hi2 in 0..4 {
                    let di = (hi2 << 1) | lsb;
                    let (e, s) = eval_paints(&a, &h_paints(x, y, di), opaque0);
                    if e < bd.0 {
                        bd = (e, di, s, ord == 1);
                    }
                }
            }
            let (x, y) = if bd.3 { (hb, ha) } else { (ha, hb) };
            if bd.0 < local_best {
                local_best = bd.0;
                if bd.0 < best.err {
                    let sel16 = finish_sel(&a, &bd.2, opaque0, trans);
                    let (hi, lo) = emit_h(x, y, bd.1, &sel16, punch, opaque0);
                    *best = Best { err: bd.0, hi, lo };
                }
            } else if it > 0 {
                break;
            }
            let d = DIST[bd.1];
            let (mut s0, mut n0, mut s1, mut n1) = ([0i32; 3], 0i32, [0i32; 3], 0i32);
            for j in 0..a.n {
                let k = bd.2[j];
                let off = if k & 1 == 0 { d } else { -d };
                if k < 2 {
                    n0 += 1;
                    for c in 0..3 {
                        s0[c] += a.px[j][c] - off;
                    }
                } else {
                    n1 += 1;
                    for c in 0..3 {
                        s1[c] += a.px[j][c] - off;
                    }
                }
            }
            let (oa, ob) = (ha, hb);
            let (mut nx, mut ny) = (x, y);
            if n0 > 0 {
                nx = code4([(s0[0] * 2 + n0) / (2 * n0), (s0[1] * 2 + n0) / (2 * n0), (s0[2] * 2 + n0) / (2 * n0)]);
            }
            if n1 > 0 {
                ny = code4([(s1[0] * 2 + n1) / (2 * n1), (s1[1] * 2 + n1) / (2 * n1), (s1[2] * 2 + n1) / (2 * n1)]);
            }
            ha = nx;
            hb = ny;
            if ha == oa && hb == ob {
                break;
            }
            if ha == hb && eff.level == 0 {
                break;
            }
        }
        if eff.th_neigh && best.err > 0 {
            h_neighbours(&a, ha, hb, punch, opaque0, trans, best);
        }
    }
}

fn t_neighbours(a: &Act, c0: [i32; 3], c1: [i32; 3], punch: bool, opaque0: bool, trans: u16, best: &mut Best) {
    for which in 0..2 {
        for c in 0..3 {
            for dlt in [-1i32, 1] {
                let (mut n0, mut n1) = (c0, c1);
                let tgt = if which == 0 { &mut n0 } else { &mut n1 };
                tgt[c] += dlt;
                if tgt[c] < 0 || tgt[c] > 15 {
                    continue;
                }
                for di in 0..8 {
                    let (e, s) = eval_paints(a, &t_paints(n0, n1, di), opaque0);
                    if e < best.err {
                        let sel16 = finish_sel(a, &s, opaque0, trans);
                        let (hi, lo) = emit_t(n0, n1, di, &sel16, punch, opaque0);
                        *best = Best { err: e, hi, lo };
                    }
                }
            }
        }
    }
}

fn h_neighbours(a: &Act, c0: [i32; 3], c1: [i32; 3], punch: bool, opaque0: bool, trans: u16, best: &mut Best) {
    for which in 0..2 {
        for c in 0..3 {
            for dlt in [-1i32, 1] {
                let (mut n0, mut n1) = (c0, c1);
                let tgt = if which == 0 { &mut n0 } else { &mut n1 };
                tgt[c] += dlt;
                if tgt[c] < 0 || tgt[c] > 15 {
                    continue;
                }
                for ord in 0..2 {
                    let (x, y) = if ord == 0 { (n0, n1) } else { (n1, n0) };
                    let lsb = (key12(x) >= key12(y)) as usize;
                    for hi2 in 0..4 {
                        let di = (hi2 << 1) | lsb;
                        let (e, s) = eval_paints(a, &h_paints(x, y, di), opaque0);
                        if e < best.err {
                            let sel16 = finish_sel(a, &s, opaque0, trans);
                            let (hi, lo) = emit_h(x, y, di, &sel16, punch, opaque0);
                            *best = Best { err: e, hi, lo };
                        }
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------------------
// RGB entry point

/// Encodes 16 RGB texels. `active`: bit i set when texel i is opaque (always all 16 unless
/// `punch`); `punch`: the punchthrough-alpha format (no individual mode; transparent texels
/// get selector 2 with the opaque bit clear). Returns the 8-byte block and its squared error
/// over the active texels.
pub fn encode_rgb(px: &[Rgb; 16], active: u16, punch: bool, eff: &Eff) -> ([u8; 8], u32) {
    if active == 0 {
        // opaque bit 0, differential with zero base, every selector 2 (transparent)
        return ([0, 0, 0, 0, 0xFF, 0xFF, 0, 0], 0);
    }
    let opaque0 = punch && active != 0xFFFF;
    let mut best = Best { err: u32::MAX, hi: 0, lo: 0 };
    // a flat block is worth an exact search whatever the effort (planar is rarely exact)
    let first = (0..16).find(|&i| active >> i & 1 == 1).unwrap();
    let flat = (0..16).all(|i| active >> i & 1 == 0 || px[i] == px[first]);
    let early = if flat { 0 } else { eff.early };
    if !opaque0 {
        search_planar(px, eff, &mut best);
    }
    if best.err > early {
        search_etc1(px, active, punch, opaque0, eff, &mut best);
    }
    if best.err > early {
        search_th(px, active, punch, opaque0, eff, &mut best);
    }
    let w = ((best.hi as u64) << 32) | best.lo as u64;
    (w.to_be_bytes(), best.err)
}

// ---------------------------------------------------------------------------------------
// EAC alpha

const fn sorted_eac() -> [[(i8, u8); 8]; 16] {
    let mut out = [[(0i8, 0u8); 8]; 16];
    let mut t = 0;
    while t < 16 {
        let mut k = 0;
        while k < 8 {
            out[t][k] = (EAC_MOD[t][k] as i8, k as u8);
            k += 1;
        }
        // insertion sort by modifier
        let mut i = 1;
        while i < 8 {
            let mut j = i;
            while j > 0 && out[t][j - 1].0 > out[t][j].0 {
                let tmp = out[t][j];
                out[t][j] = out[t][j - 1];
                out[t][j - 1] = tmp;
                j -= 1;
            }
            i += 1;
        }
        t += 1;
    }
    out
}

static EAC_SORTED: [[(i8, u8); 8]; 16] = sorted_eac();

/// Encodes 16 alpha values to an 8-byte EAC block. Returns (block, squared error).
pub fn encode_alpha(a: &[u8; 16], eff: &Eff) -> ([u8; 8], u32) {
    let (mut mn, mut mx) = (255i32, 0i32);
    for &v in a {
        mn = mn.min(v as i32);
        mx = mx.max(v as i32);
    }
    let write = |base: i32, mult: i32, table: usize, sel: &[u8; 16]| -> [u8; 8] {
        let mut bits: u64 = 0;
        for i in 0..16 {
            let p = (i & 3) * 4 + (i >> 2);
            bits |= (sel[i] as u64 & 7) << (45 - 3 * p);
        }
        [
            base as u8,
            ((mult as u8) << 4) | table as u8,
            (bits >> 40) as u8,
            (bits >> 32) as u8,
            (bits >> 24) as u8,
            (bits >> 16) as u8,
            (bits >> 8) as u8,
            bits as u8,
        ]
    };
    if mn == mx {
        // exact: table 13 selector 4 has modifier 0
        return (write(mn, 1, 13, &[4; 16]), 0);
    }
    let mut best_err = u32::MAX;
    let mut best_blk = [0u8; 8];
    let range = mx - mn;
    let mid2 = mn + mx; // twice the midpoint

    // select nearest palette entry; returns (err, sel)
    let assign = |base: i32, mult: i32, t: usize| -> (u32, [u8; 16], i32) {
        let mut pal = [0i32; 8];
        for k in 0..8 {
            let (m, _) = EAC_SORTED[t][k];
            pal[k] = cl(base + m as i32 * mult);
        }
        let mut sel = [0u8; 16];
        let mut err = 0u32;
        let mut msum = 0i32;
        for i in 0..16 {
            let v = a[i] as i32;
            let mut bk = 0;
            let mut bd = i32::MAX;
            for k in 0..8 {
                let d = (pal[k] - v).abs();
                if d < bd {
                    bd = d;
                    bk = k;
                }
            }
            err += (bd * bd) as u32;
            sel[i] = EAC_SORTED[t][bk].1;
            msum += EAC_SORTED[t][bk].0 as i32 * mult;
        }
        (err, sel, msum)
    };

    for t in 0..16 {
        let (tmin, tmax) = (EAC_SORTED[t][0].0 as i32, EAC_SORTED[t][7].0 as i32);
        let span = tmax - tmin;
        let lo_mult = (range + span - 1) / span;
        let (m_from, m_to) = if eff.alpha_all_mults {
            (1, 15)
        } else {
            ((lo_mult - 1).clamp(1, 15), (lo_mult + 1).clamp(1, 15))
        };
        for mult in m_from..=m_to {
            // start: palette centred on the range
            let mut base = ((mid2 - (tmin + tmax) * mult) as f32 / 2.0).round() as i32;
            base = base.clamp(0, 255);
            let mut tries = 0;
            let mut last = -1;
            loop {
                let (err, sel, msum) = assign(base, mult, t);
                if err < best_err {
                    best_err = err;
                    best_blk = write(base, mult, t, &sel);
                    if err == 0 {
                        return (best_blk, 0);
                    }
                }
                // least squares base: mean(a - m*mult)
                let mut s = 0i32;
                for &v in a {
                    s += v as i32;
                }
                let nb = ((s - msum) as f32 / 16.0).round() as i32;
                let nb = nb.clamp(0, 255);
                tries += 1;
                if nb == base || nb == last || tries >= 3 {
                    break;
                }
                last = base;
                base = nb;
            }
        }
    }
    (best_blk, best_err)
}
