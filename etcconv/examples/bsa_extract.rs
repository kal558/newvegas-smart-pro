//! Dev tool: pulls sample .dds files out of a Fallout BSA (v104, zlib), read only.
//!   bsa_extract <archive.bsa> <outdir> <count> [path substring] [max KiB]
//! Takes `count` evenly spaced .dds entries (optionally only paths containing the substring).
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};

struct Bits<'a> {
    d: &'a [u8],
    pos: usize,
    bit: u32,
    cnt: u32,
}
impl Bits<'_> {
    fn get(&mut self, n: u32) -> u32 {
        while self.cnt < n {
            let b = *self.d.get(self.pos).unwrap_or(&0) as u32;
            self.pos += 1;
            self.bit |= b << self.cnt;
            self.cnt += 8;
        }
        let v = self.bit & ((1u32 << n) - 1);
        self.bit >>= n;
        self.cnt -= n;
        v
    }
}

struct Huff {
    counts: [u16; 16],
    symbols: Vec<u16>,
}
fn huff(lengths: &[u8]) -> Huff {
    let mut counts = [0u16; 16];
    for &l in lengths {
        counts[l as usize] += 1;
    }
    counts[0] = 0;
    let mut offs = [0u16; 16];
    for i in 1..16 {
        offs[i] = offs[i - 1] + counts[i - 1];
    }
    let mut symbols = vec![0u16; lengths.len()];
    for (s, &l) in lengths.iter().enumerate() {
        if l != 0 {
            symbols[offs[l as usize] as usize] = s as u16;
            offs[l as usize] += 1;
        }
    }
    Huff { counts, symbols }
}
fn decode(b: &mut Bits, h: &Huff) -> u16 {
    let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
    for len in 1..16 {
        code |= b.get(1) as i32;
        let count = h.counts[len] as i32;
        if code - count < first {
            return h.symbols[(index + (code - first)) as usize];
        }
        index += count;
        first += count;
        first <<= 1;
        code <<= 1;
    }
    panic!("bad huffman code");
}

fn inflate(zdata: &[u8], expect: usize) -> Vec<u8> {
    let mut b = Bits { d: &zdata[2..], pos: 0, bit: 0, cnt: 0 };
    let mut out: Vec<u8> = Vec::with_capacity(expect);
    const LB: [u16; 29] = [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
    const LE: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
    const DB: [u16; 30] = [1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577];
    const DE: [u8; 30] = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];
    loop {
        let last = b.get(1);
        match b.get(2) {
            0 => {
                b.bit = 0;
                b.cnt = 0;
                let len = u16::from_le_bytes([b.d[b.pos], b.d[b.pos + 1]]) as usize;
                b.pos += 4;
                out.extend_from_slice(&b.d[b.pos..b.pos + len]);
                b.pos += len;
            }
            t @ (1 | 2) => {
                let (lit, dist) = if t == 1 {
                    let mut l = [8u8; 288];
                    l[144..256].fill(9);
                    l[256..280].fill(7);
                    (huff(&l), huff(&[5u8; 30]))
                } else {
                    let (nlen, ndist, ncode) = (b.get(5) as usize + 257, b.get(5) as usize + 1, b.get(4) as usize + 4);
                    const ORD: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
                    let mut cl = [0u8; 19];
                    for &o in ORD.iter().take(ncode) {
                        cl[o] = b.get(3) as u8;
                    }
                    let ch = huff(&cl);
                    let mut lens = vec![0u8; nlen + ndist];
                    let mut i = 0;
                    while i < nlen + ndist {
                        let s = decode(&mut b, &ch);
                        if s < 16 {
                            lens[i] = s as u8;
                            i += 1;
                        } else {
                            let (v, rep) = match s {
                                16 => (lens[i - 1], 3 + b.get(2)),
                                17 => (0, 3 + b.get(3)),
                                _ => (0, 11 + b.get(7)),
                            };
                            for _ in 0..rep {
                                lens[i] = v;
                                i += 1;
                            }
                        }
                    }
                    (huff(&lens[..nlen]), huff(&lens[nlen..]))
                };
                loop {
                    let s = decode(&mut b, &lit) as usize;
                    if s < 256 {
                        out.push(s as u8);
                    } else if s == 256 {
                        break;
                    } else {
                        let s = s - 257;
                        let len = LB[s] as usize + b.get(LE[s] as u32) as usize;
                        let ds = decode(&mut b, &dist) as usize;
                        let d = DB[ds] as usize + b.get(DE[ds] as u32) as usize;
                        for _ in 0..len {
                            out.push(out[out.len() - d]);
                        }
                    }
                }
            }
            _ => panic!("bad block"),
        }
        if last == 1 {
            break;
        }
    }
    out
}

fn u32le(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (bsa, outdir, count) = (&a[1], &a[2], a[3].parse::<usize>().unwrap());
    let filter = a.get(4).map(|s| s.to_lowercase()).unwrap_or_default();
    let max_kib: usize = a.get(5).and_then(|s| s.parse().ok()).unwrap_or(4096);
    let mut f = File::open(bsa).unwrap();
    let mut h = [0u8; 36];
    f.read_exact(&mut h).unwrap();
    assert_eq!(&h[0..4], b"BSA\0");
    let (flags, nfolders, nfiles, fnlen) = (u32le(&h, 12), u32le(&h, 16) as usize, u32le(&h, 20) as usize, u32le(&h, 28) as usize);
    let tfl = u32le(&h, 24) as usize;
    let compressed_default = flags & 4 != 0;
    let embed = flags & 0x100 != 0 && u32le(&h, 4) != 103;
    let dir_len = nfolders * 16 + tfl + nfolders + nfiles * 16 + fnlen;
    let mut dir = vec![0u8; dir_len];
    f.read_exact(&mut dir).unwrap();
    let mut folders = Vec::new();
    for i in 0..nfolders {
        folders.push((u32le(&dir, i * 16 + 12) as usize, u32le(&dir, i * 16 + 8) as usize));
    }
    let names_off = dir_len - fnlen;
    let mut names = dir[names_off..].split(|&b| b == 0).map(|s| String::from_utf8_lossy(s).to_string());
    let mut entries = Vec::new();
    let base_shift = fnlen as isize - 36 - (nfolders * 16) as isize; // file records offset relative to dir
    let _ = base_shift;
    // folder offset field = position of the folder's name record, minus total file name length
    for &(off, cnt) in &folders {
        let pos = off - fnlen - 36;
        let nl = dir[pos] as usize;
        let folder = String::from_utf8_lossy(&dir[pos + 1..pos + nl]).to_string();
        let mut p = pos + 1 + nl;
        for _ in 0..cnt {
            let size = u32le(&dir, p + 8);
            let offset = u32le(&dir, p + 12) as u64;
            let name = names.next().unwrap();
            entries.push((format!("{folder}\\{name}"), size, offset));
            p += 16;
        }
    }
    let dds: Vec<_> = entries.iter().filter(|e| e.0.to_lowercase().ends_with(".dds") && e.0.to_lowercase().contains(&filter)).collect();
    println!("{} files, {} matching .dds", entries.len(), dds.len());
    fs::create_dir_all(outdir).unwrap();
    let mut written = 0;
    let step = (dds.len() as f64 / count as f64).max(1.0);
    let mut k = 0.0;
    while (k as usize) < dds.len() && written < count {
        let (name, size, offset) = dds[k as usize];
        k += step;
        let stored = (size & 0x3FFF_FFFF) as usize;
        let compressed = compressed_default ^ (size & 0x4000_0000 != 0);
        f.seek(SeekFrom::Start(*offset)).unwrap();
        let mut raw = vec![0u8; stored];
        f.read_exact(&mut raw).unwrap();
        let mut body = &raw[..];
        if embed {
            body = &body[1 + body[0] as usize..];
        }
        let data = if compressed { inflate(&body[4..], u32le(body, 0) as usize) } else { body.to_vec() };
        if data.len() > max_kib * 1024 || &data[0..4] != b"DDS " {
            continue;
        }
        let flat = name.replace(['\\', '/'], "__");
        fs::write(format!("{outdir}/{flat}"), &data).unwrap();
        written += 1;
    }
    println!("wrote {written} files to {outdir}");
}
