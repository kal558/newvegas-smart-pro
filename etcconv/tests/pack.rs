//! End to end: a synthetic cooked folder with a texture pack written in the engine's real format
//! (NVTP index + parts), loose DDS files and things that must be left alone; runs the binary.
mod common;
use common::*;
use etcconv::dxt::{self, SrcFmt};
use etcconv::etc2_decode::decode_level;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn scratch(name: &str) -> PathBuf {
    let p = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

fn fnv1a(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

struct Item {
    key: u64,
    bytes: Vec<u8>,
    expect: Option<u8>, // kind it must become, None = untouched
}

fn items() -> Vec<Item> {
    let mut v = Vec::new();
    let mut add = |name: &str, bytes: Vec<u8>, expect: Option<u8>| v.push(Item { key: fnv1a(name), bytes, expect });
    add("a", make_dds(b"DXT1", &pattern(0, 128, 128, 1), 128, 128, true), Some(1));
    add("b", make_dds(b"DXT1", &pattern(4, 64, 64, 2), 64, 64, true), Some(1));
    add("c", make_dds(b"DXT1", &pattern(6, 64, 64, 3), 64, 64, true), Some(2)); // cutout: punchthrough
    add("d", make_dds(b"DXT5", &pattern(6, 128, 128, 4), 128, 128, true), Some(3));
    add("e", make_dds(b"DXT3", &pattern(2, 64, 64, 5), 64, 64, true), Some(3));
    add("f", make_dds(b"DXT1", &pattern(4, 77, 45, 6), 77, 45, true), Some(1)); // odd size
    add("g", make_dds(b"DXT5", &pattern(0, 32, 32, 7), 32, 32, false), Some(3)); // no mips
    // cubemap: must be skipped
    let mut cube = make_dds(b"DXT1", &pattern(0, 32, 32, 8), 32, 32, false);
    cube[112..116].copy_from_slice(&0xFE00u32.to_le_bytes());
    add("h", cube, None);
    // uncompressed 32-bit: skipped
    let mut raw = vec![0u8; 128 + 16 * 4];
    raw[0..4].copy_from_slice(b"DDS ");
    raw[12..16].copy_from_slice(&4u32.to_le_bytes());
    raw[16..20].copy_from_slice(&4u32.to_le_bytes());
    raw[76..80].copy_from_slice(&32u32.to_le_bytes());
    raw[80..84].copy_from_slice(&0x41u32.to_le_bytes());
    raw[88..92].copy_from_slice(&32u32.to_le_bytes());
    raw[92..108].copy_from_slice(&[0, 0, 255, 0, 0, 255, 0, 0, 255, 0, 0, 0, 0, 0, 0, 255]);
    add("i", raw, None);
    // already marked: skipped
    let mut marked = make_dds(b"DXT1", &pattern(1, 32, 32, 9), 32, 32, false);
    marked[32..36].copy_from_slice(b"ETC2");
    marked[36] = 1;
    add("j", marked, None);
    // a junk entry
    add("k", vec![1, 2, 3, 4, 5, 6, 7, 8, 9], None);
    v.sort_by_key(|i| i.key);
    v
}

/// Writes textures/textures.idx and parts in the engine's format (parts cut at `part_limit`).
fn write_pack(root: &Path, items: &[Item], part_limit: usize) {
    let dir = root.join("textures");
    fs::create_dir_all(&dir).unwrap();
    let mut idx = Vec::new();
    idx.extend_from_slice(b"NVTP");
    idx.extend_from_slice(&1u32.to_le_bytes());
    idx.extend_from_slice(&(items.len() as u32).to_le_bytes());
    let mut part = 0u16;
    let mut buf: Vec<u8> = Vec::new();
    for it in items {
        if !buf.is_empty() && buf.len() + it.bytes.len() > part_limit {
            fs::write(dir.join(format!("textures.{part:03}")), &buf).unwrap();
            part += 1;
            buf.clear();
        }
        idx.extend_from_slice(&it.key.to_le_bytes());
        idx.extend_from_slice(&part.to_le_bytes());
        idx.extend_from_slice(&0u16.to_le_bytes());
        idx.extend_from_slice(&(buf.len() as u32).to_le_bytes());
        idx.extend_from_slice(&(it.bytes.len() as u32).to_le_bytes());
        buf.extend_from_slice(&it.bytes);
    }
    fs::write(dir.join(format!("textures.{part:03}")), &buf).unwrap();
    fs::write(dir.join("textures.idx"), &idx).unwrap();
}

fn read_entries(root: &Path) -> (Vec<u8>, Vec<(u64, Vec<u8>)>) {
    let dir = root.join("textures");
    let idx = fs::read(dir.join("textures.idx")).unwrap();
    let entries = etcconv::pack::parse_index(&idx).unwrap();
    let mut out = Vec::new();
    for e in entries {
        let part = fs::read(dir.join(format!("textures.{:03}", e.part))).unwrap();
        out.push((e.key, part[e.offset as usize..(e.offset + e.len) as usize].to_vec()));
    }
    (idx, out)
}

/// PSNR between the DXT decode of `src` and the ETC2 decode of `dst`, all levels.
fn level_psnr(src: &[u8], dst: &[u8], kind: u8) -> f64 {
    let h = etcconv::dds::inspect(src).unwrap();
    let fmt = h.fmt;
    let (mut off, mut sse, mut n) = (h.data_off, 0f64, 0f64);
    for l in 0..h.levels {
        let (w, hh) = etcconv::dds::level_dims(h.width, h.height, l);
        let size = etcconv::dds::level_bytes(fmt, w, hh);
        let a = dxt_level(fmt, w, hh, &src[off..off + size]);
        let b = decode_level(kind, w, hh, &dst[off..off + size]);
        for i in 0..(w * hh) as usize {
            if kind == 2 && a[i * 4 + 3] == 0 {
                assert_eq!(b[i * 4 + 3], 0, "transparent texel lost");
                continue;
            }
            for c in 0..3 {
                let d = a[i * 4 + c] as f64 - b[i * 4 + c] as f64;
                sse += d * d;
                n += 1.0;
            }
        }
        off += size;
    }
    if sse == 0.0 { 99.0 } else { 10.0 * (65025.0 / (sse / n)).log10() }
}

fn dxt_level(fmt: SrcFmt, w: u32, h: u32, data: &[u8]) -> Vec<u8> {
    let bs = fmt.block_bytes();
    let bw = (w as usize).div_ceil(4);
    let mut out = vec![0u8; (w * h * 4) as usize];
    for (bi, blk) in data.chunks_exact(bs).enumerate() {
        let (px, _) = dxt::decode_block(fmt, blk);
        for i in 0..16 {
            let (x, y) = ((bi % bw) * 4 + i % 4, (bi / bw) * 4 + i / 4);
            if x < w as usize && y < h as usize {
                out[(y * w as usize + x) * 4..][..4].copy_from_slice(&px[i * 4..i * 4 + 4]);
            }
        }
    }
    out
}

fn run(args: &[&str]) -> (bool, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_etcconv")).args(args).output().unwrap();
    (o.status.success(), String::from_utf8_lossy(&o.stdout).to_string() + &String::from_utf8_lossy(&o.stderr))
}

fn check_converted(before: &[(u64, Vec<u8>)], after: &[(u64, Vec<u8>)], items: &[Item]) {
    assert_eq!(before.len(), after.len());
    for (((k0, b), (k1, a)), it) in before.iter().zip(after).zip(items) {
        assert_eq!(k0, k1);
        assert_eq!(b.len(), a.len(), "entry size must not change");
        match it.expect {
            None => assert_eq!(b, a, "entry must be untouched"),
            Some(kind) => {
                assert_eq!(&a[32..36], b"ETC2");
                assert_eq!(a[36], kind);
                // header identical except the marker; fourcc untouched
                assert_eq!(&b[..32], &a[..32]);
                assert_eq!(&b[37..128], &a[37..128]);
                assert_eq!(&b[84..88], &a[84..88]);
                assert_ne!(&b[128..], &a[128..], "data should have been re-encoded");
                let p = level_psnr(b, a, kind);
                assert!(p > 26.0, "key {:016x}: PSNR {p:.2}", k0);
            }
        }
    }
}

#[test]
fn pack_in_place_dry_run_out_and_rerun() {
    let root = scratch("pack_test");
    let its = items();
    write_pack(&root, &its, 12_000); // several parts
    let parts = fs::read_dir(root.join("textures")).unwrap().count() - 1;
    assert!(parts >= 3, "want several parts, got {parts}");
    // loose files: one a pack key's duplicate form, one under ui/
    let loose_a = make_dds(b"DXT5", &pattern(4, 64, 64, 10), 64, 64, true);
    fs::create_dir_all(root.join("ui/hud")).unwrap();
    fs::write(root.join("ui/hud/x.dds"), &loose_a).unwrap();
    fs::create_dir_all(root.join("textures/ab")).unwrap();
    let loose_b = make_dds(b"DXT1", &pattern(0, 64, 64, 11), 64, 64, true);
    fs::write(root.join("textures/ab/00000000000000ab.dds"), &loose_b).unwrap();
    fs::write(root.join("ui/readme.txt"), b"not a texture").unwrap();

    let (idx0, before) = read_entries(&root);
    let files_before: Vec<_> = {
        let mut v: Vec<_> = walk(&root);
        v.sort();
        v
    };

    // dry run: nothing changes
    let snap = snapshot(&root);
    let (ok, out) = run(&[root.to_str().unwrap(), "--dry-run"]);
    assert!(ok, "{out}");
    assert!(out.contains("would convert"), "{out}");
    assert_eq!(snap, snapshot(&root), "dry run must not write");

    // --out: the originals stay, the copy is converted
    let outdir = scratch("pack_test_out");
    let (ok, out) = run(&[root.to_str().unwrap(), "--out", outdir.to_str().unwrap(), "--quality", "0"]);
    assert!(ok, "{out}");
    assert_eq!(snap, snapshot(&root), "--out must not touch the source");
    let (idx_out, after_out) = read_entries(&outdir);
    assert_eq!(idx0, idx_out, "index is copied unchanged");
    check_converted(&before, &after_out, &its);

    // in place
    let (ok, out) = run(&[root.to_str().unwrap()]);
    assert!(ok, "{out}");
    println!("{out}");
    assert!(out.contains("average PSNR"), "{out}");
    let (idx1, after) = read_entries(&root);
    assert_eq!(idx0, idx1, "pack index must be byte-identical");
    check_converted(&before, &after, &its);
    // same set of files (no stray temporaries), same sizes
    let mut files_after = walk(&root);
    files_after.sort();
    assert_eq!(files_before, files_after, "no temporary files left");
    for l in [root.join("ui/hud/x.dds"), root.join("textures/ab/00000000000000ab.dds")] {
        let b = fs::read(&l).unwrap();
        assert_eq!(&b[32..36], b"ETC2", "{}", l.display());
        assert!(b[36] == 3 || b[36] == 1);
    }
    assert_eq!(fs::read(root.join("ui/readme.txt")).unwrap(), b"not a texture");
    assert_eq!(fs::metadata(root.join("ui/hud/x.dds")).unwrap().len() as usize, loose_a.len());

    // a second run converts nothing and changes nothing
    let snap2 = snapshot(&root);
    let (ok, out) = run(&[root.to_str().unwrap()]);
    assert!(ok, "{out}");
    assert!(out.contains("nothing to convert"), "{out}");
    assert!(out.contains("already ETC2"), "{out}");
    assert_eq!(snap2, snapshot(&root), "re-run must be a no-op");
}

#[test]
fn single_file_and_bad_args() {
    let root = scratch("single_file");
    let f = root.join("t.dds");
    let src = make_dds(b"DXT5", &pattern(6, 64, 64, 12), 64, 64, true);
    fs::write(&f, &src).unwrap();
    let (ok, out) = run(&[f.to_str().unwrap()]);
    assert!(ok, "{out}");
    let b = fs::read(&f).unwrap();
    assert_eq!(b.len(), src.len());
    assert_eq!((&b[32..36], b[36]), (&b"ETC2"[..], 3));
    let (ok, _) = run(&[root.join("missing").to_str().unwrap()]);
    assert!(!ok);
    let (ok, _) = run(&[]);
    assert!(!ok);
}

fn walk(p: &Path) -> Vec<PathBuf> {
    let mut v = Vec::new();
    for e in fs::read_dir(p).unwrap().flatten() {
        let q = e.path();
        if q.is_dir() {
            v.extend(walk(&q));
        } else {
            v.push(q);
        }
    }
    v
}

fn snapshot(p: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut v: Vec<_> = walk(p).into_iter().map(|f| (f.clone(), fs::read(f).unwrap())).collect();
    v.sort();
    v
}
