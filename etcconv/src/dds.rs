//! Minimal DDS header reading for DXT1/3/5 textures, and the ETC2 marker.
//!
//! The marker lives in dwReserved1[0..2] (file offsets 32..37): the ASCII bytes "ETC2" at 32
//! and one byte at 36 (1 = RGB8, 2 = RGB8 punchthrough alpha, 3 = RGBA8 EAC). The engine's
//! DDS parser (fnv-dds) never reads those bytes.

use crate::dxt::SrcFmt;

pub const MARK_OFF: usize = 32;
pub const HEADER_LEN: usize = 128;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Skip {
    NotDds,
    AlreadyEtc2,
    Cubemap,
    Volume,
    Array,
    Format(String),
    Truncated,
    BadSize,
}

impl Skip {
    pub fn label(&self) -> String {
        match self {
            Skip::NotDds => "not a DDS file".into(),
            Skip::AlreadyEtc2 => "already ETC2 (marked)".into(),
            Skip::Cubemap => "cubemap".into(),
            Skip::Volume => "volume texture".into(),
            Skip::Array => "texture array / non-2D".into(),
            Skip::Format(f) => format!("format {f} (not DXT1/3/5)"),
            Skip::Truncated => "truncated (no complete level)".into(),
            Skip::BadSize => "bad dimensions".into(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Info {
    pub fmt: SrcFmt,
    pub width: u32,
    pub height: u32,
    /// Levels present in full in the data.
    pub levels: u32,
    pub data_off: usize,
}

fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

pub fn level_dims(w: u32, h: u32, i: u32) -> (u32, u32) {
    (w.checked_shr(i).unwrap_or(0).max(1), h.checked_shr(i).unwrap_or(0).max(1))
}

pub fn level_bytes(fmt: SrcFmt, w: u32, h: u32) -> usize {
    (w as usize).div_ceil(4) * (h as usize).div_ceil(4) * fmt.block_bytes()
}

/// The converted kind (1..=3) a file is marked with, if it is marked.
pub fn marked_kind(b: &[u8]) -> Option<u8> {
    if b.len() > MARK_OFF + 4 && &b[MARK_OFF..MARK_OFF + 4] == b"ETC2" && (1..=3).contains(&b[MARK_OFF + 4]) {
        Some(b[MARK_OFF + 4])
    } else {
        None
    }
}

pub fn mark(b: &mut [u8], kind: u8) {
    b[MARK_OFF..MARK_OFF + 4].copy_from_slice(b"ETC2");
    b[MARK_OFF + 4] = kind;
}

/// Reads a DDS header. Fails (with the reason to skip the file) for anything that is not a
/// plain 2D DXT1/DXT3/DXT5 texture with at least one complete level.
pub fn inspect(b: &[u8]) -> Result<Info, Skip> {
    if b.len() < HEADER_LEN || &b[0..4] != b"DDS " {
        return Err(Skip::NotDds);
    }
    if marked_kind(b).is_some() {
        return Err(Skip::AlreadyEtc2);
    }
    let height = u32_at(b, 12);
    let width = u32_at(b, 16);
    let mips = u32_at(b, 28).max(1);
    let pf_flags = u32_at(b, 80);
    let fourcc = [b[84], b[85], b[86], b[87]];
    let caps2 = u32_at(b, 112);
    if caps2 & 0x200 != 0 {
        return Err(Skip::Cubemap);
    }
    if caps2 & 0x20_0000 != 0 {
        return Err(Skip::Volume);
    }
    if pf_flags & 0x4 == 0 {
        return Err(Skip::Format("uncompressed".into()));
    }
    let mut data_off = HEADER_LEN;
    let fmt = match &fourcc {
        b"DXT1" => SrcFmt::Dxt1,
        b"DXT3" => SrcFmt::Dxt3,
        b"DXT5" => SrcFmt::Dxt5,
        b"DX10" => {
            if b.len() < HEADER_LEN + 20 {
                return Err(Skip::Truncated);
            }
            data_off = HEADER_LEN + 20;
            let dxgi = u32_at(b, 128);
            let dim = u32_at(b, 132);
            let misc = u32_at(b, 136);
            let array = u32_at(b, 140);
            if misc & 0x4 != 0 {
                return Err(Skip::Cubemap);
            }
            if dim != 3 || array > 1 {
                return Err(Skip::Array);
            }
            match dxgi {
                71 | 72 => SrcFmt::Dxt1,
                74 | 75 => SrcFmt::Dxt3,
                77 | 78 => SrcFmt::Dxt5,
                n => return Err(Skip::Format(format!("DXGI {n}"))),
            }
        }
        f => return Err(Skip::Format(String::from_utf8_lossy(f).trim_end_matches('\0').to_string())),
    };
    if width == 0 || height == 0 || width > 16384 || height > 16384 {
        return Err(Skip::BadSize);
    }
    let mut off = data_off;
    let mut levels = 0;
    for l in 0..mips.min(32) {
        let (w, h) = level_dims(width, height, l);
        let size = level_bytes(fmt, w, h);
        if off + size > b.len() {
            break;
        }
        off += size;
        levels += 1;
    }
    if levels == 0 {
        return Err(Skip::Truncated);
    }
    Ok(Info { fmt, width, height, levels, data_off })
}
