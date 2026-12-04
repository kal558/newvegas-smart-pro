mod common;
use common::*;
use etcconv::enc::{self, Eff, Rgb};
use etcconv::etc2_decode::*;

fn blocks_from(img: &[u8], w: usize, h: usize) -> Vec<([Rgb; 16], [u8; 16])> {
    let mut v = Vec::new();
    for by in 0..h / 4 {
        for bx in 0..w / 4 {
            let mut px = [[0; 3]; 16];
            let mut a = [255u8; 16];
            for i in 0..16 {
                let o = ((by * 4 + i / 4) * w + bx * 4 + i % 4) * 4;
                px[i] = [img[o] as i32, img[o + 1] as i32, img[o + 2] as i32];
                a[i] = img[o + 3];
            }
            v.push((px, a));
        }
    }
    v
}

fn sq(px: &[Rgb; 16], dec: &[u8; 64], active: u16) -> u32 {
    let mut e = 0;
    for i in 0..16 {
        if active >> i & 1 == 1 {
            for c in 0..3 {
                let d = px[i][c] - dec[i * 4 + c] as i32;
                e += (d * d) as u32;
            }
        }
    }
    e
}

#[test]
fn reported_error_matches_the_decoder_and_psnr_is_sane() {
    for q in 0..3u8 {
        let eff = Eff::new(q);
        for pat in 0..6u32 {
            let img = pattern(pat, 128, 128, 3 + pat as u64);
            let (mut total, mut n) = (0u64, 0u64);
            for (px, _) in blocks_from(&img, 128, 128) {
                let (b, err) = enc::encode_rgb(&px, 0xFFFF, false, &eff);
                let dec = decode_block(KIND_RGB8, &b);
                assert_eq!(err, sq(&px, &dec, 0xFFFF), "pattern {pat} q{q}");
                total += err as u64;
                n += 48;
            }
            let psnr = if total == 0 { 99.0 } else { 10.0 * (65025.0 / (total as f64 / n as f64)).log10() };
            let floor = match pat {
                1 => 12.0, // uniform random noise: nothing can do much
                _ => 33.0,
            };
            assert!(psnr > floor, "pattern {pat} q{q}: {psnr:.2} dB");
            println!("q{q} pattern {pat}: {psnr:.2} dB");
        }
    }
}

#[test]
fn flat_and_extreme_blocks() {
    for q in 0..3u8 {
        let eff = Eff::new(q);
        for v in [0, 1, 2, 7, 8, 31, 100, 127, 128, 200, 247, 254, 255] {
            let px = [[v, v, v]; 16];
            let (b, err) = enc::encode_rgb(&px, 0xFFFF, false, &eff);
            let dec = decode_block(KIND_RGB8, &b);
            assert_eq!(err, sq(&px, &dec, 0xFFFF));
            assert!(err <= 16 * 3, "flat {v}: error {err}");
        }
        for c in [[255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 255, 0], [12, 200, 77]] {
            let px = [c; 16];
            let (b, err) = enc::encode_rgb(&px, 0xFFFF, false, &eff);
            assert_eq!(err, sq(&px, &decode_block(KIND_RGB8, &b), 0xFFFF));
            assert!(err <= 16 * 3 * 4, "flat {c:?}: error {err}");
        }
        // black/white split
        let px: [Rgb; 16] = std::array::from_fn(|i| if i % 4 < 2 { [0; 3] } else { [255; 3] });
        let (b, err) = enc::encode_rgb(&px, 0xFFFF, false, &eff);
        assert_eq!(err, sq(&px, &decode_block(KIND_RGB8, &b), 0xFFFF));
        assert!(err < 200, "two-colour block: {err}");
    }
}

#[test]
fn punchthrough_opaque_bit_and_transparent_texels() {
    let mut rng = Rng(99);
    for q in 0..3u8 {
        let eff = Eff::new(q);
        for round in 0..3000 {
            let base: Rgb = [(rng.next() % 256) as i32, (rng.next() % 256) as i32, (rng.next() % 256) as i32];
            let spread = (rng.next() % 60) as i32;
            let px: [Rgb; 16] = std::array::from_fn(|_| {
                [(base[0] + (rng.next() % (spread as u32 + 1)) as i32).min(255), (base[1] + (rng.next() % (spread as u32 + 1)) as i32).min(255), (base[2] + (rng.next() % (spread as u32 + 1)) as i32).min(255)]
            });
            let active: u16 = match round % 4 {
                0 => 0xFFFF,
                1 => (rng.next() & 0xFFFF) as u16 | 1,
                2 => 0xFFFF & !(1 << (rng.next() % 16)),
                _ => 1 << (rng.next() % 16),
            };
            let (b, err) = enc::encode_rgb(&px, active, true, &eff);
            let dec = decode_block(KIND_RGB8_A1, &b);
            for i in 0..16 {
                let transparent = active >> i & 1 == 0;
                assert_eq!(dec[i * 4 + 3] == 0, transparent, "texel {i} active {active:04x}");
                assert!(dec[i * 4 + 3] == 0 || dec[i * 4 + 3] == 255);
            }
            // the opaque bit is bit 33: set exactly when no texel is transparent
            let hi = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
            assert_eq!((hi >> 1) & 1 == 1, active == 0xFFFF, "opaque bit, active {active:04x}");
            assert_eq!(err, sq(&px, &dec, active));
        }
        // fully transparent block
        let (b, err) = enc::encode_rgb(&[[9; 3]; 16], 0, true, &eff);
        let dec = decode_block(KIND_RGB8_A1, &b);
        assert!(dec.chunks(4).all(|p| p == [0, 0, 0, 0]));
        assert_eq!(err, 0);
    }
}

#[test]
fn eac_alpha_exact_for_constant_and_close_otherwise() {
    let mut rng = Rng(5);
    for q in 0..3u8 {
        let eff = Eff::new(q);
        for v in 0..=255u32 {
            let (b, err) = enc::encode_alpha(&[v as u8; 16], &eff);
            assert_eq!(err, 0);
            let mut blk = [0u8; 16];
            blk[..8].copy_from_slice(&b);
            let d = decode_block(KIND_RGBA8_EAC, &blk);
            assert!((0..16).all(|i| d[i * 4 + 3] == v as u8), "constant alpha {v}");
        }
        // two-valued, ramps, noise
        let mut total = 0u64;
        for round in 0..2000 {
            let a: [u8; 16] = match round % 4 {
                0 => std::array::from_fn(|i| if i % 3 == 0 { 0 } else { 255 }),
                1 => std::array::from_fn(|i| (i * 17) as u8),
                2 => std::array::from_fn(|_| (rng.next() % 256) as u8),
                _ => {
                    let c = (rng.next() % 200) as u8;
                    std::array::from_fn(|_| c + (rng.next() % 40) as u8)
                }
            };
            let (b, err) = enc::encode_alpha(&a, &eff);
            let mut blk = [0u8; 16];
            blk[..8].copy_from_slice(&b);
            let d = decode_block(KIND_RGBA8_EAC, &blk);
            let e: u32 = (0..16).map(|i| (a[i] as i32 - d[i * 4 + 3] as i32).pow(2) as u32).sum();
            assert_eq!(e, err, "alpha error figure");
            total += e as u64;
            if round % 4 == 0 {
                assert_eq!(e, 0, "two-valued alpha 0/255 should be exact");
            }
            if round % 4 == 1 {
                assert!(e < 1700, "ramp error {e}"); // 8 levels for 16 values: >= 1156 whatever is done
            }
        }
        println!("q{q}: alpha total sq error {total}");
    }
}
