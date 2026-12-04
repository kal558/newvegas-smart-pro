//! The engine's texture pack (nvv-cooked texpak.rs): `textures/textures.idx` (little endian:
//! "NVTP", version 1, count, then 20-byte entries: key u64, part u16, pad u16, offset u32,
//! length u32) and the parts `textures.000`, `.001`... holding each DDS file's bytes
//! verbatim (no compression, no de-duplication), so same-size rewriting keeps every entry valid.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub key: u64,
    pub part: u16,
    pub offset: u32,
    pub len: u32,
}

pub fn parse_index(b: &[u8]) -> Option<Vec<Entry>> {
    if b.len() < 12 || &b[0..4] != b"NVTP" || u32::from_le_bytes(b[4..8].try_into().ok()?) != 1 {
        return None;
    }
    let n = u32::from_le_bytes(b[8..12].try_into().ok()?) as usize;
    let body = b.get(12..12usize.checked_add(n.checked_mul(20)?)?)?;
    Some(
        body.chunks_exact(20)
            .map(|c| Entry {
                key: u64::from_le_bytes(c[0..8].try_into().unwrap()),
                part: u16::from_le_bytes(c[8..10].try_into().unwrap()),
                offset: u32::from_le_bytes(c[12..16].try_into().unwrap()),
                len: u32::from_le_bytes(c[16..20].try_into().unwrap()),
            })
            .collect(),
    )
}

pub fn part_path(dir: &Path, stem: &str, part: u16) -> PathBuf {
    dir.join(format!("{stem}.{part:03}"))
}

pub struct PackRef {
    pub dir: PathBuf,
    pub stem: String,
    pub idx_path: PathBuf,
    pub entries: Vec<Entry>,
}

/// Every `*.idx` under `root` that is an NVTP pack with at least one DDS inside.
pub fn find_packs(root: &Path) -> Vec<PackRef> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        let mut names: Vec<_> = rd.flatten().collect();
        names.sort_by_key(|e| e.file_name());
        for e in names {
            let path = e.path();
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|x| x.eq_ignore_ascii_case("idx")) {
                let Ok(bytes) = std::fs::read(&path) else { continue };
                let Some(entries) = parse_index(&bytes) else { continue };
                let stem = path.file_stem().unwrap().to_string_lossy().to_string();
                if holds_dds(&dir, &stem, &entries) {
                    out.push(PackRef { dir: dir.clone(), stem, idx_path: path, entries });
                }
            }
        }
    }
    out.sort_by(|a, b| a.idx_path.cmp(&b.idx_path));
    out
}

/// True when any of the first entries of a pack starts with the DDS magic.
fn holds_dds(dir: &Path, stem: &str, entries: &[Entry]) -> bool {
    let mut file: Option<(u16, File)> = None;
    for e in entries.iter().take(64) {
        if file.as_ref().map(|f| f.0) != Some(e.part) {
            match File::open(part_path(dir, stem, e.part)) {
                Ok(f) => file = Some((e.part, f)),
                Err(_) => continue,
            }
        }
        let f = &mut file.as_mut().unwrap().1;
        let mut m = [0u8; 4];
        if e.len >= 4 && f.seek(SeekFrom::Start(e.offset as u64)).is_ok() && f.read_exact(&mut m).is_ok() && &m == b"DDS " {
            return true;
        }
    }
    false
}
