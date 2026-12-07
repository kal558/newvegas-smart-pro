//! Lists the placeable waters (PWAT) in an interior: `pwat <data> <cell hex> <plugin>...`.
use nvv_esm::Store;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let cell = u32::from_str_radix(&a[2], 16).unwrap();
    let plugins: Vec<&str> = a[3..].iter().map(|s| s.as_str()).collect();
    let store = Store::open_with_chunk(&a[1], &plugins, 1 << 20, 1 << 20).expect("open");
    let c = store.cell(cell).expect("cell");
    let scene = store.load_scene_cell(c).unwrap();
    for p in &scene.placements {
        let Some(r) = store.get(p.base).unwrap() else { continue };
        if &r.header.sig == b"PWAT" {
            let d = r.find(b"DNAM").unwrap_or_default();
            let ty = if d.len() >= 8 { store.remapper(r.plugin)(u32::from_le_bytes([d[4], d[5], d[6], d[7]])) } else { 0 };
            let w = store.get(ty).unwrap().and_then(|r| nvv_esm::sky::water_type(&r));
            println!("{:?} {:08X} base {:08X} {:?} model {:?} water {:08X} {:?}", p.pos, p.form_id, p.base, r.edid(), store.model_of(p.base).unwrap(), ty, w.map(|w| (w.edid, w.shallow, w.deep, w.opacity)));
        }
    }
}
