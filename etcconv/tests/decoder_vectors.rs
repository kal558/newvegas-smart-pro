//! Decoder checks against blocks written by hand from the Khronos ETC2 layout tables
//! (independent of the encoder). `cargo run --release --example gl_check` additionally
//! compares the decoder with the OpenGL driver's own ETC2 decoder on 200k blocks.
use etcconv::etc2_decode::*;

fn blk(hi: u32, lo: u32) -> [u8; 8] {
    (((hi as u64) << 32) | lo as u64).to_be_bytes()
}
fn px(b: &[u8; 64], i: usize) -> [u8; 4] {
    [b[i * 4], b[i * 4 + 1], b[i * 4 + 2], b[i * 4 + 3]]
}

#[test]
fn planar_all_white_and_ramp() {
    // RO=GO=BO=max, RH/GH/BH/RV/GV/BV = max: every texel 255. Bits: RO 62..57, GO 56 + 54..49,
    // BO 48,44,43,41,40,39, RH 38..34 + 32, then GH 7, BH 6, RV 6, GV 7, BV 6 bits.
    let (ro, go, bo) = (63u32, 127u32, 63u32);
    let (rh, gh, bh, rv, gv, bv) = (63u32, 127u32, 63u32, 63u32, 127u32, 63u32);
    let mut hi = (ro << 25) | ((go >> 6) << 24) | ((go & 63) << 17) | ((bo >> 5) << 16) | (((bo >> 3) & 3) << 11) | (((bo >> 1) & 3) << 8) | ((bo & 1) << 7) | ((rh >> 1) << 2) | (rh & 1) | 2;
    // overflow-forcing bits so that the block is read as planar: R and G in range, B overflowing
    hi |= ((ro >> 1) & 1) << 31 | ((go >> 1) & 1) << 23 | 7 << 13; // h + l = 3 + 3 >= 4: top 111, sign 0
    let lo = (gh << 25) | (bh << 19) | (rv << 13) | (gv << 6) | bv;
    let d = decode_block(KIND_RGB8, &blk(hi, lo));
    for i in 0..16 {
        assert_eq!(px(&d, i), [255, 255, 255, 255]);
    }
    // red ramp along x: RO = 0, RH = 63 (255), RV = 0; everything else 0
    let (ro, rh, rv) = (0u32, 63u32, 0u32);
    let hi = (ro << 25) | ((rh >> 1) << 2) | (rh & 1) | 2 | 1 << 10; // B: h+l = 0 -> top 000, sign 1
    let d = decode_block(KIND_RGB8, &blk(hi, rv << 13));
    for y in 0..4 {
        for x in 0..4 {
            // (x * 255 + 2) >> 2
            assert_eq!(px(&d, y * 4 + x), [((x as u32 * 255 + 2) >> 2) as u8, 0, 0, 255], "x{x} y{y}");
        }
    }
}

#[test]
fn individual_mode_and_modifiers() {
    // individual: left colour (4,8,12) -> (68,136,204) with table 0; right (15,0,1) -> (255,0,17)
    // with table 7; flip 0 = left/right halves. Selectors: pixel p = x*4+y; all pixels selector 0
    // (+small) except pixel (0,0) selector 3 (-large) and (3,3) selector 1 (+large).
    let hi: u32 = (4 << 28) | (15 << 24) | (8 << 20) | (0 << 16) | (12 << 12) | (1 << 8) | (0 << 5) | (7 << 2);
    let p00 = 0usize; // x=0,y=0
    let p33 = 15usize; // x=3,y=3
    let lo = (1u32 << (16 + p00)) | (1 << p00) | (1 << p33);
    let d = decode_block(KIND_RGB8, &blk(hi, lo));
    assert_eq!(px(&d, 0), [68 - 8, 136 - 8, 204 - 8, 255]); // table 0: -large = -8
    assert_eq!(px(&d, 1), [70, 138, 206, 255]); // +small 2
    assert_eq!(px(&d, 3), [255, 47, 64, 255]); // table 7: +small = 47 (red clamps at 255)
    assert_eq!(px(&d, 15), [255, 183, 17 + 183, 255]); // +large 183
}

#[test]
fn differential_mode() {
    // base (16,16,16) -> 132; deltas (+3,-4,0) -> (19,12,16) -> (156, 99, 132); tables 1 and 2;
    // flip 1 (top/bottom); all selectors 2 (-small): top -5, bottom -9.
    let hi: u32 = (16 << 27) | (3 << 24) | (16 << 19) | (4 << 16) | (16 << 11) | (0 << 8) | (1 << 5) | (2 << 2) | 2 | 1;
    let lo = 0xFFFF_0000u32; // msb 1, lsb 0 for all
    let d = decode_block(KIND_RGB8, &blk(hi, lo));
    for i in 0..8 {
        assert_eq!(px(&d, i), [132 - 5, 132 - 5, 132 - 5, 255]);
    }
    for i in 8..16 {
        assert_eq!(px(&d, i), [156 - 9, 99 - 9, 132 - 9, 255]);
    }
}

#[test]
fn punchthrough_transparent_and_opaque() {
    // differential, base (16,16,16)=132, no delta, table 1 ({5,17}), flip 0.
    // opaque = 0: selector 0 -> 132, 1 -> 149, 2 -> transparent, 3 -> 115
    let hi: u32 = (16 << 27) | (16 << 19) | (16 << 11) | (1 << 5) | (1 << 2);
    let mut lo = 0u32;
    let sels = [0u32, 1, 2, 3];
    for y in 0..4 {
        for x in 0..4 {
            let p = x * 4 + y;
            let s = sels[y];
            lo |= ((s >> 1) & 1) << (16 + p) | (s & 1) << p;
        }
    }
    let d = decode_block(KIND_RGB8_A1, &blk(hi, lo));
    assert_eq!(px(&d, 0), [132, 132, 132, 255]);
    assert_eq!(px(&d, 4), [149, 149, 149, 255]);
    assert_eq!(px(&d, 8), [0, 0, 0, 0]);
    assert_eq!(px(&d, 12), [115, 115, 115, 255]);
    // opaque = 1 (bit 33): ETC1 tables again: selector 0 -> +5, 1 -> +17, 2 -> -5, 3 -> -17
    let d = decode_block(KIND_RGB8_A1, &blk(hi | 2, lo));
    assert_eq!(px(&d, 0), [137, 137, 137, 255]);
    assert_eq!(px(&d, 4), [149, 149, 149, 255]);
    assert_eq!(px(&d, 8), [127, 127, 127, 255]);
    assert_eq!(px(&d, 12), [115, 115, 115, 255]);
}

#[test]
fn t_mode_paint_colours() {
    // R0 = 5 (hi 2 bits 1, lo 2 bits 1), G0 = 6, B0 = 7 ; C1 = (8, 9, 10); distance index 4 (23).
    // h + l = 1 + 1 < 4: top bits 000, bit 58 = 1 so R + dR < 0 (R5 = 1, dR = -3).
    let (r0, g0, b0, r1, g1, b1) = (5u32, 6u32, 7u32, 8u32, 9u32, 10u32);
    let (da, db) = (2u32, 0u32); // index 4
    let hi = ((r0 >> 2) << 27) | ((r0 & 3) << 24) | (1 << 26) | (g0 << 20) | (b0 << 16) | (r1 << 12) | (g1 << 8) | (b1 << 4) | (da << 2) | 2 | db;
    // selector s for pixel (x, y) = y (rows 0..3 = paint 0..3)
    let mut lo = 0u32;
    for y in 0..4u32 {
        for x in 0..4u32 {
            let p = x * 4 + y;
            lo |= ((y >> 1) & 1) << (16 + p) | (y & 1) << p;
        }
    }
    let d = decode_block(KIND_RGB8, &blk(hi, lo));
    let c0 = [5 * 17, 6 * 17, 7 * 17];
    let c1 = [8 * 17, 9 * 17, 10 * 17];
    for x in 0..4 {
        assert_eq!(px(&d, x), [c0[0] as u8, c0[1] as u8, c0[2] as u8, 255]);
        assert_eq!(px(&d, 4 + x), [(c1[0] + 23) as u8, (c1[1] + 23) as u8, (c1[2] + 23) as u8, 255]);
        assert_eq!(px(&d, 8 + x), [c1[0] as u8, c1[1] as u8, c1[2] as u8, 255]);
        assert_eq!(px(&d, 12 + x), [(c1[0] - 23) as u8, (c1[1] - 23) as u8, (c1[2] - 23) as u8, 255]);
    }
}

#[test]
fn h_mode_paint_colours_and_parity() {
    // C0 = (2, 3, 4), C1 = (10, 11, 12): key0 < key1 so the distance LSB is 0; d index bits
    // da = 1, db = 1 -> index 6 (41). G + dG must overflow, R + dR must not.
    let (r0, g0, b0, r1, g1, b1) = (2u32, 3u32, 4u32, 10u32, 11u32, 12u32);
    let (da, db) = (1u32, 1u32);
    let mut hi = (r0 << 27) | ((g0 >> 1) << 24) | ((g0 & 1) << 20) | (((b0 >> 3) & 1) << 19) | (((b0 >> 1) & 3) << 16) | ((b0 & 1) << 15) | (r1 << 11) | ((g1 >> 1) << 8) | ((g1 & 1) << 7) | (b1 << 3) | (da << 2) | 2 | db;
    hi |= ((g0 >> 3) & 1) << 31; // R + dR in range (G0 bit 3 is 0 -> 0)
    // G5 = (top3, G0 bit 0 = 1, B0 bit 3 = 0) -> h = 2; dG low bits l = (B0 >> 1) & 3 = 2: h + l = 4 -> top 111, sign 0
    hi |= 7 << 21;
    let mut lo = 0u32;
    for y in 0..4u32 {
        for x in 0..4u32 {
            let p = x * 4 + y;
            lo |= ((y >> 1) & 1) << (16 + p) | (y & 1) << p;
        }
    }
    let d = decode_block(KIND_RGB8, &blk(hi, lo));
    let (c0, c1) = ([34, 51, 68], [170, 187, 204]);
    let add = |c: [i32; 3], s: i32| [(c[0] + s).clamp(0, 255) as u8, (c[1] + s).clamp(0, 255) as u8, (c[2] + s).clamp(0, 255) as u8, 255];
    assert_eq!(px(&d, 0), add(c0, 41));
    assert_eq!(px(&d, 4), add(c0, -41));
    assert_eq!(px(&d, 8), add(c1, 41));
    assert_eq!(px(&d, 12), add(c1, -41));
    // swapping the two colours flips the ordering bit: with the same d bits the distance is 7 (64)
    let hs = {
        let (r0, g0, b0, r1, g1, b1) = (r1, g1, b1, r0, g0, b0);
        let mut h = (r0 << 27) | ((g0 >> 1) << 24) | ((g0 & 1) << 20) | (((b0 >> 3) & 1) << 19) | (((b0 >> 1) & 3) << 16) | ((b0 & 1) << 15) | (r1 << 11) | ((g1 >> 1) << 8) | ((g1 & 1) << 7) | (b1 << 3) | (da << 2) | 2 | db;
        h |= ((g0 >> 3) & 1) << 31; // G0 = 11: bit 3 set
        // G5 = (top3, G0 bit 0 = 1, B0 bit 3 = 1): h = 3, l = (12 >> 1) & 3 = 2 -> top 111, sign 0
        h |= 7 << 21;
        h
    };
    let d = decode_block(KIND_RGB8, &blk(hs, lo));
    assert_eq!(px(&d, 0), add(c1, 64));
    assert_eq!(px(&d, 4), add(c1, -64));
    assert_eq!(px(&d, 8), add(c0, 64));
}

#[test]
fn eac_alpha() {
    // base 128, multiplier 2, table 13 ({-1,-2,-3,-10,0,1,2,9}); selectors: texel p uses (p % 8)
    let mut bits: u64 = 0;
    for x in 0..4 {
        for y in 0..4 {
            let p = x * 4 + y;
            bits |= ((p % 8) as u64) << (45 - 3 * p);
        }
    }
    let mut b = [0u8; 16];
    b[0] = 128;
    b[1] = (2 << 4) | 13;
    for k in 0..6 {
        b[2 + k] = (bits >> (40 - 8 * k)) as u8;
    }
    // colour half: constant (differential, base 16 = 132, selector 0 + small 2)
    let c = blk((16 << 27) | (16 << 19) | (16 << 11) | 2 | 0, 0);
    b[8..].copy_from_slice(&c);
    let d = decode_block(KIND_RGBA8_EAC, &b);
    let t = [-1, -2, -3, -10, 0, 1, 2, 9];
    for x in 0..4 {
        for y in 0..4 {
            let p = x * 4 + y;
            assert_eq!(d[(y * 4 + x) * 4 + 3] as i32, 128 + t[p % 8] * 2, "x{x} y{y}");
        }
    }
    // clamping
    b[0] = 250;
    b[1] = 15 << 4; // multiplier 15, table 0 ({-3,-6,-9,-15,2,5,8,14})
    let d = decode_block(KIND_RGBA8_EAC, &b);
    assert_eq!(d[3], 205); // texel (0,0), selector 0: 250 - 45
    assert_eq!(d[(3 * 4 + 1) * 4 + 3], 255); // texel p = 7 = (x1, y3), selector 7: 250 + 210 clamps
}

#[test]
fn level_decode_crops_edges() {
    // 5x3 image = 2x1 blocks; a constant differential block
    let c = blk((16 << 27) | (16 << 19) | (16 << 11) | 2, 0);
    let mut data = Vec::new();
    data.extend_from_slice(&c);
    data.extend_from_slice(&c);
    let out = decode_level(KIND_RGB8, 5, 3, &data);
    assert_eq!(out.len(), 5 * 3 * 4);
    assert!(out.chunks(4).all(|p| p == [134, 134, 134, 255]));
    // a missing block decodes as transparent black, no panic
    let out = decode_level(KIND_RGB8, 5, 3, &data[..8]);
    assert_eq!(&out[16..20], &[0, 0, 0, 0]);
}
