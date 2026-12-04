//! DXT1/3/5 (BC1/2/3) block decoding. Texels are row-major (index y*4+x).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SrcFmt {
    Dxt1,
    Dxt3,
    Dxt5,
}

impl SrcFmt {
    pub fn block_bytes(self) -> usize {
        match self {
            SrcFmt::Dxt1 => 8,
            _ => 16,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            SrcFmt::Dxt1 => "DXT1",
            SrcFmt::Dxt3 => "DXT3",
            SrcFmt::Dxt5 => "DXT5",
        }
    }
}

#[inline]
fn expand565(c: u16) -> [i32; 3] {
    let r = ((c >> 11) & 31) as i32;
    let g = ((c >> 5) & 63) as i32;
    let b = (c & 31) as i32;
    [(r << 3) | (r >> 2), (g << 2) | (g >> 4), (b << 3) | (b >> 2)]
}

/// The colour half of a DXT block (8 bytes): 16 RGB texels and a mask of the transparent
/// ones (bit i = texel i; DXT1 colour 0 <= colour 1 and index 3). `four_colour_only`: DXT3/5
/// colour blocks always use the four-colour mode.
pub fn decode_color(b: &[u8], four_colour_only: bool) -> ([[i32; 3]; 16], u16) {
    let c0 = u16::from_le_bytes([b[0], b[1]]);
    let c1 = u16::from_le_bytes([b[2], b[3]]);
    let idx = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
    let a = expand565(c0);
    let z = expand565(c1);
    let four = four_colour_only || c0 > c1;
    let mut pal = [[0i32; 3]; 4];
    pal[0] = a;
    pal[1] = z;
    for k in 0..3 {
        if four {
            pal[2][k] = (2 * a[k] + z[k]) / 3;
            pal[3][k] = (a[k] + 2 * z[k]) / 3;
        } else {
            pal[2][k] = (a[k] + z[k]) / 2;
            pal[3][k] = 0;
        }
    }
    let mut px = [[0i32; 3]; 16];
    let mut trans = 0u16;
    for i in 0..16 {
        let s = ((idx >> (2 * i)) & 3) as usize;
        px[i] = pal[s];
        if !four && s == 3 {
            trans |= 1 << i;
        }
    }
    (px, trans)
}

/// True when a DXT1 block uses its transparent index (colour 0 <= colour 1 and an index 3).
#[inline]
pub fn dxt1_has_transparent(b: &[u8]) -> bool {
    let c0 = u16::from_le_bytes([b[0], b[1]]);
    let c1 = u16::from_le_bytes([b[2], b[3]]);
    if c0 > c1 {
        return false;
    }
    let idx = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
    (idx & (idx >> 1) & 0x5555_5555) != 0
}

pub fn decode_alpha_dxt3(b: &[u8]) -> [u8; 16] {
    std::array::from_fn(|i| ((b[i / 2] >> (4 * (i % 2))) & 15) * 17)
}

pub fn decode_alpha_dxt5(b: &[u8]) -> [u8; 16] {
    let (a0, a1) = (b[0] as u32, b[1] as u32);
    let pal: [u32; 8] = if a0 > a1 {
        std::array::from_fn(|k| match k {
            0 => a0,
            1 => a1,
            k => ((8 - k as u32) * a0 + (k as u32 - 1) * a1) / 7,
        })
    } else {
        std::array::from_fn(|k| match k {
            0 => a0,
            1 => a1,
            6 => 0,
            7 => 255,
            k => ((6 - k as u32) * a0 + (k as u32 - 1) * a1) / 5,
        })
    };
    let bits = b[2..8].iter().rev().fold(0u64, |acc, &x| (acc << 8) | x as u64);
    std::array::from_fn(|i| pal[((bits >> (3 * i)) & 7) as usize] as u8)
}

/// A whole DXT block to 16 RGBA texels (RGBA bytes, row-major) and the transparent mask
/// (DXT1 only; transparent texels are 0,0,0,0).
pub fn decode_block(fmt: SrcFmt, b: &[u8]) -> ([u8; 64], u16) {
    let mut out = [255u8; 64];
    match fmt {
        SrcFmt::Dxt1 => {
            let (px, trans) = decode_color(b, false);
            for i in 0..16 {
                if trans >> i & 1 == 1 {
                    out[i * 4..i * 4 + 4].copy_from_slice(&[0, 0, 0, 0]);
                } else {
                    out[i * 4] = px[i][0] as u8;
                    out[i * 4 + 1] = px[i][1] as u8;
                    out[i * 4 + 2] = px[i][2] as u8;
                }
            }
            (out, trans)
        }
        _ => {
            let a = if fmt == SrcFmt::Dxt3 { decode_alpha_dxt3(&b[0..8]) } else { decode_alpha_dxt5(&b[0..8]) };
            let (px, _) = decode_color(&b[8..16], true);
            for i in 0..16 {
                out[i * 4] = px[i][0] as u8;
                out[i * 4 + 1] = px[i][1] as u8;
                out[i * 4 + 2] = px[i][2] as u8;
                out[i * 4 + 3] = a[i];
            }
            (out, 0)
        }
    }
}
