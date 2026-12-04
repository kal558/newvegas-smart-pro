// linker for aarch64 Linux: zig's clang+lld, glibc 2.28 and newer. Long command lines come as
// @files with one quoted argument a line; those are filtered the same way.
fn fix(a: &str) -> Option<String> {
    match a.trim_matches('"') {
        "-lgcc_s" | "-lgcc_eh" => Some("-lunwind".into()),
        "-lgcc" | "-no-pie" => None,
        x if x.starts_with("--target=") || x.starts_with("-Wl,-O") || x.contains("fix-cortex-a53") => None,
        _ => Some(a.to_string()),
    }
}
fn main() {
    let mut c = std::process::Command::new("zig");
    c.args(["cc", "-target", "aarch64-linux-gnu.2.28", "-mcpu=cortex_a53"]);
    for a in std::env::args().skip(1) {
        if let Some(f) = a.strip_prefix('@') {
            let t = std::fs::read_to_string(f).expect("response file");
            let t: Vec<String> = t.lines().filter_map(fix).collect();
            let g = format!("{f}.zig");
            std::fs::write(&g, t.join("\n")).expect("response file");
            c.arg(format!("@{g}"));
        } else if let Some(a) = fix(&a) {
            c.arg(a);
        }
    }
    std::process::exit(c.status().expect("zig").code().unwrap_or(1));
}
