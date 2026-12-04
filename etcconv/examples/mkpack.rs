//! Dev tool: packs every .dds of some folders into a cooked-folder texture pack in the engine's
//! real format (textures/textures.idx + textures.000..., parts of up to 32 MiB), keys = FNV-1a of
//! the file name. `mkpack <out cooked dir> <dds folder>...`
use std::fs;
fn fnv1a(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let dir = std::path::Path::new(&a[1]).join("textures");
    fs::create_dir_all(&dir).unwrap();
    let mut items: Vec<(u64, Vec<u8>)> = Vec::new();
    for d in &a[2..] {
        for e in fs::read_dir(d).unwrap().flatten() {
            let name = format!("{d}/{}", e.file_name().to_string_lossy());
            items.push((fnv1a(&name), fs::read(e.path()).unwrap()));
        }
    }
    items.sort_by_key(|i| i.0);
    items.dedup_by_key(|i| i.0);
    let mut idx = b"NVTP".to_vec();
    idx.extend_from_slice(&1u32.to_le_bytes());
    idx.extend_from_slice(&(items.len() as u32).to_le_bytes());
    let (mut part, mut buf) = (0u16, Vec::<u8>::new());
    for (k, b) in &items {
        if !buf.is_empty() && buf.len() + b.len() > 32 << 20 {
            fs::write(dir.join(format!("textures.{part:03}")), &buf).unwrap();
            part += 1;
            buf.clear();
        }
        idx.extend_from_slice(&k.to_le_bytes());
        idx.extend_from_slice(&part.to_le_bytes());
        idx.extend_from_slice(&0u16.to_le_bytes());
        idx.extend_from_slice(&(buf.len() as u32).to_le_bytes());
        idx.extend_from_slice(&(b.len() as u32).to_le_bytes());
        buf.extend_from_slice(b);
    }
    fs::write(dir.join(format!("textures.{part:03}")), &buf).unwrap();
    fs::write(dir.join("textures.idx"), &idx).unwrap();
    println!("{} textures in {} parts", items.len(), part + 1);
}
