//! etcconv: converts the DXT1/3/5 textures of a cooked folder (the texture pack and any loose
//! .dds files) to ETC2, keeping every file's size, mip chain and header.

use etcconv::convert::{self, psnr, Region, Stats};
use etcconv::enc::Eff;
use etcconv::pack;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

const USAGE: &str = "usage: etcconv <cooked folder | file.dds> [--out <folder>] [--dry-run] [--quality 0|1|2] [--threads N] [-v]

  Converts DXT1/DXT3/DXT5 DDS textures to ETC2 (RGB8, RGB8 punchthrough alpha, RGBA8 EAC).
  Finds the texture pack(s) (textures/textures.idx + parts) and every loose .dds file below
  the folder. File sizes, mip chains, DDS headers and pack indexes stay as they are; a
  converted DDS carries \"ETC2\" + a kind byte (1 RGB8, 2 RGB8 A1, 3 RGBA8 EAC) at file
  offset 32. Already converted, uncompressed and cubemap files are skipped.

  --out <folder>   write the converted texture files (pack parts, index, loose .dds, same
                   relative paths) there instead of changing the cooked folder
  --dry-run        analyse only: report what would be converted, write nothing
  --quality N      encoder effort: 0 fast, 1 normal (default), 2 best
  --threads N      worker threads (default: all cores)
  -v               list every pack part and loose file as it is handled

  Without --out every changed file is first written beside the original as <name>.etc2tmp
  and all of them are renamed over the originals together at the very end, so an interrupted
  run leaves the folder as it was (plus stray .etc2tmp files, which are safe to delete).";

struct Opts {
    root: PathBuf,
    out: Option<PathBuf>,
    dry: bool,
    quality: u8,
    threads: usize,
    verbose: bool,
}

fn parse_args() -> Result<Opts, String> {
    let mut root = None;
    let mut out = None;
    let mut dry = false;
    let mut quality = 1u8;
    let mut threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
    let mut verbose = false;
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--out" => out = Some(PathBuf::from(it.next().ok_or("--out needs a folder")?)),
            "--dry-run" => dry = true,
            "-v" | "--verbose" => verbose = true,
            "--quality" => {
                quality = it.next().ok_or("--quality needs 0, 1 or 2")?.parse().map_err(|_| "bad --quality")?;
                if quality > 2 {
                    return Err("--quality is 0, 1 or 2".into());
                }
            }
            "--threads" => threads = it.next().ok_or("--threads needs a number")?.parse().map_err(|_| "bad --threads")?,
            "-h" | "--help" => return Err(String::new()),
            s if s.starts_with("--") => return Err(format!("unknown option {s}")),
            _ => {
                if root.replace(PathBuf::from(a)).is_some() {
                    return Err("only one input folder".into());
                }
            }
        }
    }
    Ok(Opts { root: root.ok_or("no cooked folder given")?, out, dry, quality, threads: threads.max(1), verbose })
}

fn mib(b: u64) -> f64 {
    b as f64 / 1048576.0
}

/// A file to put in place at the end: (temporary file, final file).
type Pending = Vec<(PathBuf, PathBuf)>;

fn write_result(o: &Opts, original: &Path, bytes: &[u8], pending: &mut Pending) -> std::io::Result<()> {
    match &o.out {
        Some(out) => {
            let base = if o.root.is_file() { o.root.parent().unwrap_or(Path::new("")) } else { o.root.as_path() };
            let rel = original.strip_prefix(base).unwrap_or(original);
            let dst = out.join(rel);
            if let Some(p) = dst.parent() {
                fs::create_dir_all(p)?;
            }
            fs::write(&dst, bytes)
        }
        None => {
            let mut name = original.file_name().unwrap().to_os_string();
            name.push(".etc2tmp");
            let tmp = original.with_file_name(name);
            fs::write(&tmp, bytes)?;
            pending.push((tmp, original.to_path_buf()));
            Ok(())
        }
    }
}

fn find_loose(root: &Path, skip_under: Option<&Path>) -> Vec<PathBuf> {
    if root.is_file() {
        return vec![root.to_path_buf()];
    }
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_dir() {
                if skip_under.is_some_and(|s| fs::canonicalize(&p).map(|c| c == s).unwrap_or(false)) {
                    continue;
                }
                stack.push(p);
            } else if ft.is_file() && p.extension().is_some_and(|x| x.eq_ignore_ascii_case("dds")) {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

fn run() -> Result<(), String> {
    let o = match parse_args() {
        Ok(o) => o,
        Err(e) => {
            if !e.is_empty() {
                eprintln!("etcconv: {e}\n");
            }
            eprintln!("{USAGE}");
            std::process::exit(if e.is_empty() { 0 } else { 2 });
        }
    };
    if !o.root.exists() {
        return Err(format!("{} does not exist", o.root.display()));
    }
    if let Some(out) = &o.out {
        if let (Ok(a), Ok(b)) = (fs::canonicalize(&o.root), fs::canonicalize(out)) {
            if a == b {
                return Err("--out is the input folder: leave --out out to convert in place".into());
            }
        }
    }
    let eff = Eff::new(o.quality);
    let t_all = Instant::now();
    let mut stats = Stats::default();
    let mut pending: Pending = Vec::new();
    let mut files_changed = 0usize;

    println!(
        "etcconv: {} ({}, quality {}, {} threads)",
        o.root.display(),
        if o.dry { "dry run" } else if o.out.is_some() { "writing to --out" } else { "in place" },
        o.quality,
        o.threads
    );

    let packs = if o.root.is_file() { Vec::new() } else { pack::find_packs(&o.root) };
    if packs.is_empty() && !o.root.is_file() {
        println!("  no texture pack found (looked for NVTP *.idx files holding DDS data)");
    }
    for pk in &packs {
        let t = Instant::now();
        let mut parts: Vec<u16> = pk.entries.iter().map(|e| e.part).collect();
        parts.sort_unstable();
        parts.dedup();
        let mut ps = Stats::default();
        for &part in &parts {
            let path = pack::part_path(&pk.dir, &pk.stem, part);
            let mut buf = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let mut regions = Vec::new();
            let mut spans: Vec<(usize, usize)> = Vec::new();
            for e in pk.entries.iter().filter(|e| e.part == part) {
                let (off, len) = (e.offset as usize, e.len as usize);
                if off + len > buf.len() {
                    *ps.skipped.entry("entry outside its part file".to_string()).or_insert(0) += 1;
                    continue;
                }
                if len < 4 || &buf[off..off + 4] != b"DDS " {
                    *ps.skipped.entry("pack entry that is not a DDS".to_string()).or_insert(0) += 1;
                    continue;
                }
                spans.push((off, off + len));
                regions.push(Region { buf: 0, off, len });
            }
            spans.sort_unstable();
            if spans.windows(2).any(|w| w[0].1 > w[1].0) {
                // overlapping entries would be converted twice; the marker makes a second pass
                // skip, but refuse rather than guess
                return Err(format!("{}: overlapping index entries", path.display()));
            }
            let mut bufs = [std::mem::take(&mut buf)];
            let changed = convert::process(&mut bufs, &regions, &eff, o.threads, o.dry, &mut ps);
            if o.verbose {
                println!("  {}: {} entries, changed: {}", path.display(), regions.len(), changed[0]);
            }
            if !o.dry && (changed[0] || o.out.is_some()) {
                write_result(&o, &path, &bufs[0], &mut pending).map_err(|e| format!("{}: {e}", path.display()))?;
                files_changed += 1;
            }
        }
        if !o.dry && o.out.is_some() {
            let bytes = fs::read(&pk.idx_path).map_err(|e| format!("{}: {e}", pk.idx_path.display()))?;
            write_result(&o, &pk.idx_path, &bytes, &mut pending).map_err(|e| e.to_string())?;
        }
        println!(
            "  pack {}: {} parts, {} textures to convert ({:.1} MiB), {:.1} s",
            pk.idx_path.display(),
            parts.len(),
            ps.converted.iter().sum::<u64>(),
            mib(ps.bytes_converted),
            t.elapsed().as_secs_f32()
        );
        stats.merge(&ps);
    }

    // loose .dds files, in batches so memory stays bounded
    let skip_out = o.out.as_deref().and_then(|p| fs::canonicalize(p).ok());
    let loose: Vec<PathBuf> = find_loose(&o.root, skip_out.as_deref()).into_iter().filter(|p| !o.out.as_deref().is_some_and(|out| p.starts_with(out))).collect();
    if !loose.is_empty() {
        let t = Instant::now();
        let mut ls = Stats::default();
        let mut i = 0;
        while i < loose.len() {
            let mut bufs: Vec<Vec<u8>> = Vec::new();
            let mut paths: Vec<&PathBuf> = Vec::new();
            let mut total = 0usize;
            while i < loose.len() && (bufs.is_empty() || total < 192 << 20) {
                match fs::read(&loose[i]) {
                    Ok(b) => {
                        total += b.len();
                        bufs.push(b);
                        paths.push(&loose[i]);
                    }
                    Err(e) => eprintln!("  cannot read {}: {e}", loose[i].display()),
                }
                i += 1;
            }
            let regions: Vec<Region> = bufs.iter().enumerate().map(|(k, b)| Region { buf: k, off: 0, len: b.len() }).collect();
            let changed = convert::process(&mut bufs, &regions, &eff, o.threads, o.dry, &mut ls);
            if !o.dry {
                for (k, p) in paths.iter().enumerate() {
                    if changed[k] || o.out.is_some() {
                        write_result(&o, p, &bufs[k], &mut pending).map_err(|e| format!("{}: {e}", p.display()))?;
                        if changed[k] {
                            files_changed += 1;
                        }
                    }
                }
            }
            if o.verbose {
                for (k, p) in paths.iter().enumerate() {
                    let ps = ls.per_texture.iter().find(|x| x.0 == k);
                    println!("  {} changed: {} {}", p.display(), changed[k], ps.map(|x| format!("kind {} {:.2} dB", x.1, x.2)).unwrap_or_default());
                }
            }
        }
        println!("  {} loose .dds files, {} to convert ({:.1} MiB), {:.1} s", loose.len(), ls.converted.iter().sum::<u64>(), mib(ls.bytes_converted), t.elapsed().as_secs_f32());
        stats.merge(&ls);
    }

    // commit: rename every temporary file over its original
    if !pending.is_empty() {
        for (tmp, dst) in &pending {
            fs::rename(tmp, dst).map_err(|e| format!("replacing {}: {e} (the converted copy is {})", dst.display(), tmp.display()))?;
        }
    }

    let total_time = t_all.elapsed().as_secs_f64();
    println!();
    println!("textures seen:        {}", stats.seen);
    println!(
        "{}:  RGB8 {}, RGB8 punchthrough {}, RGBA8 EAC {}  ({:.1} MiB of DDS data, {} blocks)",
        if o.dry { "would convert" } else { "converted    " },
        stats.converted[1],
        stats.converted[2],
        stats.converted[3],
        mib(stats.bytes_converted),
        stats.blocks
    );
    if stats.skipped.is_empty() {
        println!("skipped:              0");
    } else {
        for (k, v) in &stats.skipped {
            println!("skipped:              {v} x {k}");
        }
    }
    if stats.reserved_overwritten > 0 {
        println!("note: {} files had non-zero bytes at offset 32..37 (dwReserved1); overwritten with the marker", stats.reserved_overwritten);
    }
    if o.dry {
        println!("(dry run: nothing encoded, no PSNR)");
    } else if stats.psnr_n > 0 {
        let pw = psnr(stats.total.sse_rgb, stats.total.n_rgb * 3).unwrap_or(0.0);
        println!("average PSNR (RGB):   {:.2} dB per texture (lossless capped at 60), {:.2} dB over all texels  (vs the DXT decode)", stats.psnr_sum / stats.psnr_n as f64, pw);
        if stats.alpha_psnr_n > 0 {
            let pa = psnr(stats.total.sse_a, stats.total.n_a).unwrap_or(0.0);
            println!("average PSNR (alpha): {:.2} dB per texture, {:.2} dB over all texels  (RGBA8 EAC textures)", stats.alpha_psnr_sum / stats.alpha_psnr_n as f64, pa);
        }
        if stats.converted[2] > 0 {
            println!("punchthrough alpha:   {} texels differ from the DXT1 transparent mask (0 expected)", stats.total.alpha_mismatch);
        }
        let mbs = stats.bytes_converted as f64 / 1048576.0 / stats.encode_secs.max(1e-9);
        println!("encode time:          {:.2} s ({:.1} MiB/s of DDS data), total {:.2} s", stats.encode_secs, mbs, total_time);
        println!("files rewritten:      {}", files_changed);
    } else {
        println!("nothing to convert. total {:.2} s", total_time);
    }
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        eprintln!("etcconv: {e}");
        std::process::exit(1);
    }
}
