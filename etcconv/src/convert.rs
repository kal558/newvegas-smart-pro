//! Texture conversion: planning (which kind each DDS becomes), the block jobs run on all
//! cores, in-place rewriting of the buffers, and the statistics.

use crate::dds::{self, Skip};
use crate::dxt::{self, SrcFmt};
use crate::enc::{self, Eff, Rgb};
use crate::etc2_decode::{self, KIND_RGB8, KIND_RGB8_A1, KIND_RGBA8_EAC};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Clone, Debug)]
pub struct Level {
    /// Offset of the level's first block from the start of the DDS file.
    pub off: usize,
    pub w: u32,
    pub h: u32,
}

#[derive(Clone, Debug)]
pub struct Plan {
    pub fmt: SrcFmt,
    pub kind: u8,
    pub levels: Vec<Level>,
}

impl Plan {
    pub fn blocks(&self) -> u64 {
        self.levels.iter().map(|l| (l.w as u64).div_ceil(4) * (l.h as u64).div_ceil(4)).sum()
    }
}

/// Decides how a DDS file is to be converted, or why it is to be skipped. The kind of a DXT1
/// texture is 2 (punchthrough) when any block of any converted level really uses its
/// transparent index, else 1; DXT3/DXT5 become kind 3.
pub fn plan_region(region: &[u8]) -> Result<Plan, Skip> {
    let info = dds::inspect(region)?;
    let mut levels = Vec::new();
    let mut off = info.data_off;
    for l in 0..info.levels {
        let (w, h) = dds::level_dims(info.width, info.height, l);
        levels.push(Level { off, w, h });
        off += dds::level_bytes(info.fmt, w, h);
    }
    let kind = match info.fmt {
        SrcFmt::Dxt1 => {
            let mut transparent = false;
            'scan: for (i, lv) in levels.iter().enumerate() {
                let end = if i + 1 < levels.len() { levels[i + 1].off } else { off };
                for blk in region[lv.off..end].chunks_exact(8) {
                    if dxt::dxt1_has_transparent(blk) {
                        transparent = true;
                        break 'scan;
                    }
                }
            }
            if transparent {
                KIND_RGB8_A1
            } else {
                KIND_RGB8
            }
        }
        _ => KIND_RGBA8_EAC,
    };
    Ok(Plan { fmt: info.fmt, kind, levels })
}

#[derive(Default, Clone, Copy, Debug)]
pub struct Acc {
    pub sse_rgb: u64,
    /// texels counted in sse_rgb (each has three channels)
    pub n_rgb: u64,
    pub sse_a: u64,
    pub n_a: u64,
    pub alpha_mismatch: u64,
}

impl Acc {
    fn add(&mut self, o: &Acc) {
        self.sse_rgb += o.sse_rgb;
        self.n_rgb += o.n_rgb;
        self.sse_a += o.sse_a;
        self.n_a += o.n_a;
        self.alpha_mismatch += o.alpha_mismatch;
    }
}

pub fn psnr(sse: u64, n: u64) -> Option<f64> {
    if n == 0 {
        return None;
    }
    if sse == 0 {
        return Some(99.0);
    }
    Some(10.0 * (255.0f64 * 255.0 / (sse as f64 / n as f64)).log10())
}

// ---------------------------------------------------------------------------------------
// block cache (identical source blocks in the interior of a level encode identically)

#[derive(Clone, Copy)]
struct CEntry {
    valid: bool,
    kind: u8,
    key: [u8; 16],
    out: [u8; 16],
    sse_rgb: u32,
    sse_a: u32,
    mism: u8,
    nrgb: u8,
}

pub struct Cache {
    e: Vec<CEntry>,
}

impl Cache {
    pub fn new() -> Cache {
        Cache { e: vec![CEntry { valid: false, kind: 0, key: [0; 16], out: [0; 16], sse_rgb: 0, sse_a: 0, mism: 0, nrgb: 0 }; 4096] }
    }
}

impl Default for Cache {
    fn default() -> Self {
        Self::new()
    }
}

fn slot(key: &[u8; 16], kind: u8) -> usize {
    let a = u64::from_le_bytes(key[0..8].try_into().unwrap());
    let b = u64::from_le_bytes(key[8..16].try_into().unwrap());
    let h = (a ^ b.rotate_left(29) ^ (kind as u64) << 56).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    (h >> 52) as usize
}

// ---------------------------------------------------------------------------------------

/// Converts `count` consecutive blocks of one level starting at block `first`. `src` holds
/// exactly those blocks. Returns the ETC2 blocks (same length) and accumulates the error
/// against the DXT decode into `acc`.
#[allow(clippy::too_many_arguments)]
pub fn convert_blocks(fmt: SrcFmt, kind: u8, w: u32, h: u32, first: usize, count: usize, src: &[u8], eff: &Eff, cache: &mut Cache, acc: &mut Acc) -> Vec<u8> {
    let sbs = fmt.block_bytes();
    let bw = (w as usize).div_ceil(4);
    let mut out = vec![0u8; count * sbs];
    for k in 0..count {
        let bi = first + k;
        let (bx, by) = (bi % bw, bi / bw);
        let vw = (w as usize - bx * 4).min(4);
        let vh = (h as usize - by * 4).min(4);
        let interior = vw == 4 && vh == 4;
        let sb = &src[k * sbs..(k + 1) * sbs];
        let mut key = [0u8; 16];
        key[..sbs].copy_from_slice(sb);
        let s = slot(&key, kind);
        if interior {
            let c = &cache.e[s];
            if c.valid && c.kind == kind && c.key == key {
                out[k * sbs..(k + 1) * sbs].copy_from_slice(&c.out[..sbs]);
                acc.sse_rgb += c.sse_rgb as u64;
                acc.n_rgb += c.nrgb as u64;
                if kind == KIND_RGBA8_EAC {
                    acc.sse_a += c.sse_a as u64;
                    acc.n_a += 16;
                }
                acc.alpha_mismatch += c.mism as u64;
                continue;
            }
        }
        // source texels
        let (rgba, trans_src) = dxt::decode_block(fmt, sb);
        let mut px: [Rgb; 16] = std::array::from_fn(|i| [rgba[i * 4] as i32, rgba[i * 4 + 1] as i32, rgba[i * 4 + 2] as i32]);
        let mut alpha: [u8; 16] = std::array::from_fn(|i| rgba[i * 4 + 3]);
        let mut trans = trans_src;
        if !interior {
            // texels outside the image copy the nearest visible one (they are never drawn)
            let (opx, oal, otr) = (px, alpha, trans);
            for y in 0..4 {
                for x in 0..4 {
                    let (sy, sx) = (y.min(vh - 1), x.min(vw - 1));
                    let (d, s) = (y * 4 + x, sy * 4 + sx);
                    px[d] = opx[s];
                    alpha[d] = oal[s];
                    trans = (trans & !(1 << d)) | (((otr >> s) & 1) << d);
                }
            }
        }
        let blk: [u8; 16] = match kind {
            KIND_RGBA8_EAC => {
                let (ab, _) = enc::encode_alpha(&alpha, eff);
                let (cb, _) = enc::encode_rgb(&px, 0xFFFF, false, eff);
                let mut b = [0u8; 16];
                b[..8].copy_from_slice(&ab);
                b[8..].copy_from_slice(&cb);
                b
            }
            _ => {
                let (cb, _) = enc::encode_rgb(&px, !trans, kind == KIND_RGB8_A1, eff);
                let mut b = [0u8; 16];
                b[..8].copy_from_slice(&cb);
                b
            }
        };
        out[k * sbs..(k + 1) * sbs].copy_from_slice(&blk[..sbs]);
        // measure against the source decode (visible texels only), through the decoder
        let dec = etc2_decode::decode_block(kind, &blk);
        let (mut sse_rgb, mut sse_a, mut mism, mut nrgb) = (0u32, 0u32, 0u8, 0u8);
        for y in 0..vh {
            for x in 0..vw {
                let i = y * 4 + x;
                let (s, d) = (&rgba[i * 4..i * 4 + 4], &dec[i * 4..i * 4 + 4]);
                if kind == KIND_RGB8_A1 {
                    let src_transparent = trans_src >> i & 1 == 1;
                    if (d[3] == 0) != src_transparent {
                        mism += 1;
                    }
                    if src_transparent {
                        continue;
                    }
                }
                nrgb += 1;
                for c in 0..3 {
                    let e = s[c] as i32 - d[c] as i32;
                    sse_rgb += (e * e) as u32;
                }
                if kind == KIND_RGBA8_EAC {
                    let e = s[3] as i32 - d[3] as i32;
                    sse_a += (e * e) as u32;
                }
            }
        }
        let npx = (vw * vh) as u64;
        acc.sse_rgb += sse_rgb as u64;
        acc.n_rgb += nrgb as u64;
        if kind == KIND_RGBA8_EAC {
            acc.sse_a += sse_a as u64;
            acc.n_a += npx;
        }
        acc.alpha_mismatch += mism as u64;
        if interior {
            cache.e[s] = CEntry { valid: true, kind, key, out: blk, sse_rgb, sse_a, mism, nrgb };
        }
    }
    out
}

// ---------------------------------------------------------------------------------------
// statistics

#[derive(Default, Debug, Clone)]
pub struct Stats {
    pub seen: u64,
    pub converted: [u64; 4],
    pub bytes_converted: u64,
    pub blocks: u64,
    pub skipped: BTreeMap<String, u64>,
    pub total: Acc,
    pub psnr_sum: f64,
    pub psnr_n: u64,
    pub alpha_psnr_sum: f64,
    pub alpha_psnr_n: u64,
    pub encode_secs: f64,
    pub reserved_overwritten: u64,
    /// (region index within the process call, kind, RGB PSNR) of every converted texture of the last call
    pub per_texture: Vec<(usize, u8, f64)>,
}

impl Stats {
    pub fn note_skip(&mut self, s: &Skip) {
        *self.skipped.entry(s.label()).or_insert(0) += 1;
    }
    pub fn merge(&mut self, o: &Stats) {
        self.seen += o.seen;
        for k in 0..4 {
            self.converted[k] += o.converted[k];
        }
        self.bytes_converted += o.bytes_converted;
        self.blocks += o.blocks;
        for (k, v) in &o.skipped {
            *self.skipped.entry(k.clone()).or_insert(0) += v;
        }
        self.total.add(&o.total);
        self.psnr_sum += o.psnr_sum;
        self.psnr_n += o.psnr_n;
        self.alpha_psnr_sum += o.alpha_psnr_sum;
        self.alpha_psnr_n += o.alpha_psnr_n;
        self.encode_secs += o.encode_secs;
        self.reserved_overwritten += o.reserved_overwritten;
    }
}

/// One DDS file inside a buffer.
#[derive(Clone, Copy, Debug)]
pub struct Region {
    pub buf: usize,
    pub off: usize,
    pub len: usize,
}

const CHUNK_BLOCKS: usize = 2048;

struct Job {
    tex: usize,
    level: usize,
    first: usize,
    count: usize,
}

/// Converts every convertible DDS in `regions` (slices of `bufs`) in place. Returns, for each
/// buffer, whether it changed. With `dry_run` only plans (nothing is encoded or modified).
pub fn process(bufs: &mut [Vec<u8>], regions: &[Region], eff: &Eff, threads: usize, dry_run: bool, stats: &mut Stats) -> Vec<bool> {
    let mut changed = vec![false; bufs.len()];
    stats.per_texture.clear();
    // 1. plan (parallel over regions: the DXT1 transparency scan reads every block)
    let plans: Vec<Result<Plan, Skip>> = {
        let bufs_ref: &[Vec<u8>] = bufs;
        let next = AtomicUsize::new(0);
        let mut res: Vec<(usize, Result<Plan, Skip>)> = Vec::with_capacity(regions.len());
        std::thread::scope(|s| {
            let hs: Vec<_> = (0..threads.max(1))
                .map(|_| {
                    s.spawn(|| {
                        let mut mine = Vec::new();
                        loop {
                            let i = next.fetch_add(1, Ordering::Relaxed);
                            if i >= regions.len() {
                                break;
                            }
                            let r = regions[i];
                            mine.push((i, plan_region(&bufs_ref[r.buf][r.off..r.off + r.len])));
                        }
                        mine
                    })
                })
                .collect();
            for h in hs {
                res.extend(h.join().unwrap());
            }
        });
        res.sort_by_key(|x| x.0);
        res.into_iter().map(|x| x.1).collect()
    };
    let mut jobs: Vec<Job> = Vec::new();
    for (t, p) in plans.iter().enumerate() {
        stats.seen += 1;
        match p {
            Err(e) => stats.note_skip(e),
            Ok(plan) => {
                let r = regions[t];
                stats.converted[plan.kind as usize] += 1;
                stats.bytes_converted += r.len as u64;
                stats.blocks += plan.blocks();
                for (l, lv) in plan.levels.iter().enumerate() {
                    let n = (lv.w as usize).div_ceil(4) * (lv.h as usize).div_ceil(4);
                    let mut first = 0;
                    while first < n {
                        let count = CHUNK_BLOCKS.min(n - first);
                        jobs.push(Job { tex: t, level: l, first, count });
                        first += count;
                    }
                }
            }
        }
    }
    if dry_run {
        return changed;
    }
    // 2. encode (parallel over block chunks)
    let t0 = std::time::Instant::now();
    let mut results: Vec<(usize, Vec<u8>)> = Vec::with_capacity(jobs.len());
    let mut accs: Vec<Acc> = vec![Acc::default(); regions.len()];
    {
        let bufs_ref: &[Vec<u8>] = bufs;
        let next = AtomicUsize::new(0);
        let jobs_ref = &jobs;
        let plans_ref = &plans;
        std::thread::scope(|s| {
            let hs: Vec<_> = (0..threads.max(1))
                .map(|_| {
                    s.spawn(|| {
                        let mut cache = Cache::new();
                        let mut mine: Vec<(usize, Vec<u8>)> = Vec::new();
                        let mut my_acc: Vec<(usize, Acc)> = Vec::new();
                        loop {
                            let ji = next.fetch_add(1, Ordering::Relaxed);
                            if ji >= jobs_ref.len() {
                                break;
                            }
                            let j = &jobs_ref[ji];
                            let plan = plans_ref[j.tex].as_ref().unwrap();
                            let r = regions[j.tex];
                            let lv = &plan.levels[j.level];
                            let sbs = plan.fmt.block_bytes();
                            let a = r.off + lv.off + j.first * sbs;
                            let src = &bufs_ref[r.buf][a..a + j.count * sbs];
                            let mut acc = Acc::default();
                            let out = convert_blocks(plan.fmt, plan.kind, lv.w, lv.h, j.first, j.count, src, eff, &mut cache, &mut acc);
                            mine.push((ji, out));
                            my_acc.push((j.tex, acc));
                        }
                        (mine, my_acc)
                    })
                })
                .collect();
            for h in hs {
                let (m, a) = h.join().unwrap();
                results.extend(m);
                for (t, acc) in a {
                    accs[t].add(&acc);
                }
            }
        });
    }
    stats.encode_secs += t0.elapsed().as_secs_f64();
    // 3. write back
    for (ji, out) in results {
        let j = &jobs[ji];
        let plan = plans[j.tex].as_ref().unwrap();
        let r = regions[j.tex];
        let sbs = plan.fmt.block_bytes();
        let a = r.off + plan.levels[j.level].off + j.first * sbs;
        bufs[r.buf][a..a + out.len()].copy_from_slice(&out);
    }
    for (t, p) in plans.iter().enumerate() {
        if let Ok(plan) = p {
            let r = regions[t];
            let b = &mut bufs[r.buf][r.off..r.off + r.len];
            if b[dds::MARK_OFF..dds::MARK_OFF + 5].iter().any(|&x| x != 0) {
                stats.reserved_overwritten += 1;
            }
            dds::mark(b, plan.kind);
            changed[r.buf] = true;
            let a = accs[t];
            stats.total.add(&a);
            if let Some(p) = psnr(a.sse_rgb, a.n_rgb * 3) {
                stats.per_texture.push((t, plan.kind, p));
                stats.psnr_sum += p.min(60.0);
                stats.psnr_n += 1;
            }
            if plan.kind == KIND_RGBA8_EAC {
                if let Some(p) = psnr(a.sse_a, a.n_a) {
                    stats.alpha_psnr_sum += p.min(60.0);
                    stats.alpha_psnr_n += 1;
                }
            }
        }
    }
    changed
}
