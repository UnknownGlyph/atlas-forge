//! Smooth borders in a project file: kept through a save and a read, and
//! the file says it needs the version that knows them; a project without
//! them is written in the version it needs, as before.

use map_core::worldgen::{generate, WorldSpec};

#[test]
fn smooth_borders_survive_a_save() {
    let (d, _) = generate(&WorldSpec { seed: 2, countries: 6, rivers: 3, ..WorldSpec::default() }).unwrap();
    let bytes = map_io::project::to_bytes(&d).unwrap();
    let back = map_io::project::from_bytes(&bytes).unwrap();
    assert!(back.topo.edges.values().all(|e| e.smooth));
    assert_eq!(back.topo.edges.len(), d.topo.edges.len());
    assert!(back.rivers.keys().all(|id| back.curves.contains_key(id)));
    assert_eq!(back.format_version, map_core::doc::FORMAT_VERSION);
    // the version written is the one the content needs: smooth borders need 12
    let version = |b: &[u8]| u32::from_le_bytes(b[8..12].try_into().unwrap());
    assert_eq!(version(&bytes), 12);
    let plain = map_io::project::to_bytes(&map_core::sample::demo_world()).unwrap();
    assert!(version(&plain) < 12);
}
