mod common;
use common::*;
use etcconv::convert::{self, Cache, Acc, psnr};
use etcconv::dds;
use etcconv::enc::Eff;
use etcconv::etc2_decode::*;
use etcconv::dxt::SrcFmt;

/// Converts one DDS through the real code path; returns (kind, psnr rgb, psnr alpha, seconds).
fn convert_file(dds_bytes: &[u8], q: u8) -> (u8, f64, f64, f64, Vec<u8>) {
    let plan = convert::plan_region(dds_bytes).unwrap();
    let eff = Eff::new(q);
    let mut out = dds_bytes.to_vec();
    let mut cache = Cache::new();
    let mut acc = Acc::default();
    let t = std::time::Instant::now();
    for lv in &plan.levels {
        let sbs = plan.fmt.block_bytes();
        let n = (lv.w as usize).div_ceil(4) * (lv.h as usize).div_ceil(4);
        let src = &dds_bytes[lv.off..lv.off + n * sbs];
        let o = convert::convert_blocks(plan.fmt, plan.kind, lv.w, lv.h, 0, n, src, &eff, &mut cache, &mut acc);
        out[lv.off..lv.off + n * sbs].copy_from_slice(&o);
    }
    let secs = t.elapsed().as_secs_f64();
    dds::mark(&mut out, plan.kind);
    (plan.kind, psnr(acc.sse_rgb, acc.n_rgb * 3).unwrap(), psnr(acc.sse_a, acc.n_a).unwrap_or(0.0), secs, out)
}

#[test]
fn quality_table() {
    let cases: &[(&str, u32, &[u8; 4], usize)] = &[
        ("gradient DXT1", 0, b"DXT1", 256),
        ("noise DXT1", 1, b"DXT1", 256),
        ("shapes DXT1", 2, b"DXT1", 256),
        ("checker DXT1", 3, b"DXT1", 256),
        ("photo-ish DXT1", 4, b"DXT1", 256),
        ("flat DXT1", 5, b"DXT1", 256),
        ("leaf DXT1 (cutout)", 6, b"DXT1", 256),
        ("photo-ish DXT5", 4, b"DXT5", 256),
        ("leaf DXT5", 6, b"DXT5", 256),
        ("shapes DXT3", 2, b"DXT3", 256),
        ("odd size DXT1 77x45", 4, b"DXT1", 77),
    ];
    for q in 0..3u8 {
        println!("--- quality {q}");
        for (name, pat, fcc, size) in cases {
            let (w, h) = if *size == 77 { (77, 45) } else { (*size, *size) };
            let img = pattern(*pat, w, h, 7);
            let d = make_dds(fcc, &img, w, h, true);
            let (kind, p, pa, secs, out) = convert_file(&d, q);
            let blocks: usize = convert::plan_region(&d).unwrap().blocks() as usize;
            println!("{name:24} kind {kind} rgb {p:6.2} dB alpha {pa:6.2} dB  {:6.2} us/block", secs * 1e6 / blocks as f64);
            assert_eq!(out.len(), d.len());
            if *pat != 1 { assert!(p > 28.0, "{name} q{q}: {p}"); }
        }
    }
    let _ = (SrcFmt::Dxt1, decode_level(1, 1, 1, &[0; 8]));
}
