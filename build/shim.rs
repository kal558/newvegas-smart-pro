// one program under several names: g++/gcc/ar -> the matching zig tool; as -> zig's assembler;
// dlltool -> Rust's bundled GNU dlltool told to use that assembler (zig's own dlltool makes
// import libraries that GNU ld truncates)
fn main() {
    let exe = std::env::current_exe().unwrap();
    let me = exe.file_stem().unwrap().to_string_lossy().to_string();
    let mut a: Vec<String> = std::env::args().skip(1).collect();
    let mut c;
    if me == "dlltool" {
        c = std::process::Command::new(std::env::var("GNU_DLLTOOL").expect("GNU_DLLTOOL"));
        c.arg("-S").arg(exe.with_file_name("as.exe"));
    } else {
        c = std::process::Command::new("zig");
        match me.as_str() {
            "ar" => { c.arg("ar"); }
            "as" => {
                a.retain(|x| x != "--64");
                c.args(["cc", "-target", "x86_64-windows-gnu", "-c", "-x", "assembler"]);
            }
            m => {
                a.retain(|x| !x.starts_with("--target=") && x != "-m64");
                c.args([if m == "g++" { "c++" } else { "cc" }, "-target", "x86_64-windows-gnu", "-fno-sanitize=undefined"]);
            }
        }
    }
    std::process::exit(c.args(a).status().expect("tool").code().unwrap_or(1));
}
