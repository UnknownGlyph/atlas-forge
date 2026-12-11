//! Native project format (`.atlas`):
//!
//! ```text
//! "ATLASMAP" (8 bytes) | format version (u32 LE) | LZ4(size-prefixed) MessagePack(Document)
//! ```
//! Field names are stored (`to_vec_named`) so new optional fields with serde
//! defaults stay backward compatible. Saves are atomic (temp file + rename).

use map_core::doc::{Document, FORMAT_VERSION};
use map_core::topo::ensure_rev_above;
use map_core::world_book::{WorldBook, ROOT};
use std::path::Path;
use std::sync::Arc;

const MAGIC: &[u8; 8] = b"ATLASMAP";
pub const EXTENSION: &str = "atlas";

pub fn to_bytes(doc: &Document) -> Result<Vec<u8>, String> {
    // Older readers must reject features absent from their format, rather
    // than silently stripping the star chart or climate on their next save.
    let mut stored = doc.clone();
    if let Some(book) = &stored.book {
        book.validate()?;
        WorldBook::switch(&mut stored, ROOT, None)?;
    }
    validate_generated(&stored)?;
    if let Some(book) = &stored.book {
        for board in book.boards.values().filter_map(|board| board.doc.as_deref()) {
            validate_generated(board)?;
        }
    }
    let version = stored_version(&stored);
    stored.format_version = version;
    let body = rmp_serde::to_vec_named(&stored).map_err(|e| format!("序列化失败: {e}"))?;
    let size = u32::try_from(body.len()).map_err(|_| "工程超过 LZ4 块格式可记录的长度")?;
    let capacity = lz4_flex::block::get_maximum_output_size(body.len()) + 16;
    let mut out = Vec::new();
    out.try_reserve_exact(capacity).map_err(|e| format!("无法分配压缩缓冲区: {e}"))?;
    out.resize(capacity, 0);
    out[..8].copy_from_slice(MAGIC);
    out[8..12].copy_from_slice(&version.to_le_bytes());
    out[12..16].copy_from_slice(&size.to_le_bytes());
    let written = lz4_flex::block::compress_into(&body, &mut out[16..]).map_err(|e| format!("压缩失败: {e}"))?;
    drop(body);
    out.truncate(16 + written);
    out.shrink_to_fit();
    Ok(out)
}

/// The format a project switched to its root board is written in: the
/// newest any of its boards needs.
fn stored_version(stored: &Document) -> u32 {
    let mut version = content_version(stored);
    if let Some(book) = &stored.book {
        version = version.max(if book.worldview.is_some() { 8 } else { 5 });
        for board in book.boards.values().filter_map(|board| board.doc.as_deref()) {
            version = version.max(content_version(board));
        }
    }
    version
}

/// The format `doc` would be saved in (the lowest that holds all it has).
pub fn required_format(doc: &Document) -> u32 {
    let mut stored = doc.clone();
    if stored.book.is_some() && WorldBook::switch(&mut stored, ROOT, None).is_err() {
        return FORMAT_VERSION;
    }
    stored_version(&stored)
}

/// Released versions and the newest project format each reads.
pub const RELEASES: &[(&str, u32)] = &[("0.2.1-alpha", 8), ("0.2.2-alpha", 9), ("0.2.3-alpha", 11), ("0.2.4-alpha", 11), ("0.2.5-alpha", 11), ("0.3.0-alpha", 13)];

/// The oldest release that opens a project of format `version`; none when
/// only builds newer than every release do.
pub fn oldest_release_reading(version: u32) -> Option<&'static str> {
    RELEASES.iter().find(|(_, reads)| *reads >= version).map(|(name, _)| *name)
}

/// What first needed format `version` (see the handover notes).
pub fn format_brings(version: u32) -> &'static str {
    match version {
        0..=1 => "基础地图",
        2 => "气候数据",
        3 | 4 => "自定义星图",
        5 => "世界资料与画板",
        6 => "平面画板、外交关系",
        7 => "多体系统、天体模型",
        8 => "世界观、环境、可视化",
        9 => "实色笔触",
        10 => "轨道方向与 J₂",
        11 => "像素标志",
        12 => "平滑边界",
        _ => "城市平面（街道、地块、建筑）",
    }
}

/// The commit this program was built from, when the build knew it.
pub fn build_commit() -> Option<&'static str> {
    option_env!("ATLAS_BUILD_COMMIT")
}

/// The newest format the release named like this program reads, when that
/// is less than this build reads (a build from newer sources).
pub fn release_reads_less() -> Option<u32> {
    RELEASES.iter().find(|(name, _)| *name == env!("CARGO_PKG_VERSION")).map(|(_, reads)| *reads).filter(|reads| *reads < FORMAT_VERSION)
}

/// Whether some release opens a project of format `version`.
pub fn released_can_read(version: u32) -> bool {
    oldest_release_reading(version).is_some()
}

/// This program: its version, the commit it was built from when known,
/// and the project formats it reads. A build newer than the release of the
/// same number says so, with what that release reads.
pub fn build_description() -> String {
    let version = env!("CARGO_PKG_VERSION");
    let commit = build_commit().map(|c| format!(" · {c}")).unwrap_or_default();
    match release_reads_less() {
        Some(reads) => format!("{version}{commit}（源码构建，读写工程格式 1–{FORMAT_VERSION}；发布版 {version} 只读到格式 {reads}）"),
        None => format!("{version}{commit}（工程格式 1–{FORMAT_VERSION}）"),
    }
}

/// A line for after saving: the format written, and, when releases cannot
/// open it, what needs it and which ones can (none yet: a newer build).
pub fn format_note(version: u32) -> String {
    let newest = RELEASES.last().map_or(0, |(_, reads)| *reads);
    if version <= newest {
        return format!("工程格式 {version}");
    }
    match oldest_release_reading(version) {
        Some(release) => format!("工程格式 {version}（{}；需要 {release} 或更新版本）", format_brings(version)),
        None => format!("工程格式 {version}（{}；已发布的版本都打不开，需要同样新的构建）", format_brings(version)),
    }
}

/// The oldest reader that can round-trip the data of one independent map.
fn content_version(doc: &Document) -> u32 {
    use map_core::{area::Pattern, styles::Look};

    let chart = doc.star_chart.as_deref();
    if doc.urban.as_ref().is_some_and(|plan| !plan.is_empty()) {
        13
    } else if doc.topo.edges.values().any(|edge| edge.smooth) {
        12
    } else if doc.symbols.values().any(|symbol| symbol.pixels.is_some()) {
        11
    } else if chart.is_some_and(|s| s.requires_orbital_elements_format()) {
        10
    } else if doc.areas.values().any(|area| area.pattern == Pattern::Solid)
        || doc.styles.iter().any(|style| matches!(&style.look, Look::Area(area) if area.pattern == Pattern::Solid))
    {
        9
    } else if doc.environment.is_some() || doc.visualization.is_some() {
        8
    } else if chart.is_some_and(|s| s.requires_extended_format()) {
        7
    } else if doc.paper.is_some() || doc.diplomacy.is_some() {
        6
    } else if let Some(chart) = chart {
        if chart.moon.is_default() { 3 } else { 4 }
    } else if doc.climate.is_some() {
        2
    } else {
        1
    }
}

pub fn from_bytes(bytes: &[u8]) -> Result<Document, String> {
    decode(unpack(bytes)?)
}

pub(crate) fn from_owned_bytes(bytes: Vec<u8>) -> Result<Document, String> {
    let body = unpack(&bytes)?;
    drop(bytes);
    decode(body)
}

fn unpack(bytes: &[u8]) -> Result<Vec<u8>, String> {
    if bytes.len() < 12 || &bytes[..8] != MAGIC {
        return Err("不是 Atlas 工程文件".into());
    }
    let version = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
    if version > FORMAT_VERSION {
        return Err(format!("文件版本 {version} 高于本程序支持的版本 {FORMAT_VERSION}，请升级软件"));
    }
    let (size, compressed) = lz4_flex::block::uncompressed_size(&bytes[12..]).map_err(|e| format!("解压失败: {e}"))?;
    // One LZ4 length-extension byte can describe at most 255 bytes. Reject
    // impossible size prefixes before reserving or touching their memory.
    if size > compressed.len().saturating_mul(255) {
        return Err("解压失败: 声明长度与压缩数据不符".into());
    }
    let mut body = Vec::new();
    body.try_reserve_exact(size).map_err(|e| format!("无法分配解压缓冲区: {e}"))?;
    body.resize(size, 0);
    let written = lz4_flex::block::decompress_into(compressed, &mut body).map_err(|e| format!("解压失败: {e}"))?;
    if written != size {
        return Err("解压失败: 解压后的长度与文件头不符".into());
    }
    Ok(body)
}

fn decode(body: Vec<u8>) -> Result<Document, String> {
    let mut doc: Document = rmp_serde::from_slice(&body).map_err(|e| format!("文件损坏: {e}"))?;
    drop(body);
    if let Some(book) = doc.book.as_mut() {
        book.validate()?;
        let boards = &mut Arc::make_mut(book).boards;
        let ids: Vec<_> = boards.keys().copied().collect();
        for id in ids {
            if let Some(board) = boards.get_mut(&id).and_then(|board| board.doc.as_mut()) {
                restore(Arc::make_mut(board))?;
            }
        }
        WorldBook::switch(&mut doc, ROOT, None)?;
    }
    restore(&mut doc)?;
    Ok(doc)
}

fn validate_generated(doc: &Document) -> Result<(), String> {
    if let Some(terrain) = &doc.terrain {
        let cells = u64::from(terrain.w) * u64::from(terrain.h);
        if cells == 0 || cells != terrain.heights.len() as u64 {
            return Err("地形网格尺寸与高程数据不符".into());
        }
    }
    if let Some(p) = &doc.environment { p.validate()?; }
    if let Some(p) = &doc.visualization { p.validate()?; }
    if let Some(p) = &doc.urban { p.validate()?; }
    Ok(())
}

fn restore(doc: &mut Document) -> Result<(), String> {
    if doc.home_view.is_some_and(|view| !view.valid()) {
        return Err("工程默认视角的经纬度无效".into());
    }
    if let Some(paper) = doc.paper { paper.validate()?; }
    if let Some(diplomacy) = &doc.diplomacy { diplomacy.validate()?; }
    if let Some(p) = &doc.climate { p.validate_storage()?; }
    validate_generated(doc)?;
    if let Some(chart) = &doc.star_chart { chart.validate()?; }
    doc.format_version = FORMAT_VERSION;
    let mut seen = std::collections::HashSet::new();
    let shared: Vec<_> = doc.symbols.iter().filter_map(|(&id, symbol)| {
        let art = symbol.pixels.as_ref()?;
        if let Some(same) = seen.get(art) {
            Some((id, Arc::clone(same)))
        } else {
            seen.insert(art.clone());
            None
        }
    }).collect();
    for (id, art) in shared {
        doc.symbols.get_mut(&id).unwrap().pixels = Some(art);
    }
    // merges before the fix could leave a unit its own parent
    doc.drop_self_parents();
    doc.topo.rebuild_index();
    // ownership in the selected year is derived, not stored
    doc.refresh_time_view();
    // geometry revisions must stay unique within this process (two files
    // may carry the same numbers for different shapes): give each face a
    // fresh one, so revision-keyed caches never mix files up
    let max_rev = doc.topo.faces.values().map(|f| f.rev).max().unwrap_or(0);
    ensure_rev_above(max_rev);
    let ids: Vec<_> = doc.topo.faces.keys().copied().collect();
    for f in ids {
        doc.topo.faces.get_mut(&f).unwrap().rev = map_core::topo::next_rev();
    }
    Ok(())
}

/// The document with every face revision set to 0: revisions are cache
/// keys renewed on load, not content (for comparing documents in tests).
#[cfg(test)]
pub(crate) fn without_revs(d: &Document) -> Document {
    let mut d = d.clone();
    let ids: Vec<_> = d.topo.faces.keys().copied().collect();
    for f in ids {
        d.topo.faces.get_mut(&f).unwrap().rev = 0;
    }
    d
}

/// Save atomically: write a temp file, flush it to disk, then rename over
/// the target. An interruption at any point leaves the old file intact.
pub fn save(path: &Path, doc: &Document) -> Result<(), String> {
    let bytes = to_bytes(doc)?;
    crate::recovery::write_atomic(path, &bytes).map_err(|e| format!("保存失败: {e}"))
}

/// The `k`-th backup of a project file: `name.atlas.bak{k}` beside it.
pub fn backup_path(path: &Path, k: usize) -> std::path::PathBuf {
    let mut s = path.as_os_str().to_os_string();
    s.push(format!(".bak{k}"));
    std::path::PathBuf::from(s)
}

/// [`save`], first keeping the file being replaced as `.bak1` (the one
/// before that `.bak2`, … up to `keep`; the oldest dropped). A backup that
/// cannot be made does not stop the save.
pub fn save_with_backups(path: &Path, doc: &Document, keep: usize) -> Result<(), String> {
    save_snapshot(path, doc, keep).map(drop)
}

/// Save with rotating backups, returning the committed bytes for callers
/// that also send this exact snapshot to another destination.
///
/// The backups turn over only once the new file is complete on disk, so a
/// failed write (a full disk) costs no backup. The file being replaced
/// becomes `.bak1` through a second name (a hard link) rather than a copy:
/// with a project of a gigabyte the copy read and wrote the whole file
/// again on every save, including the one made on closing. Where links are
/// not available (FAT drives, some network shares) it is copied as before.
pub fn save_snapshot(path: &Path, doc: &Document, keep: usize) -> Result<Vec<u8>, String> {
    use std::io::Write;
    let bytes = to_bytes(doc)?;
    crate::recovery::write_atomic_then(path, |file| file.write_all(&bytes), || {
        if keep > 0 && path.exists() {
            let _ = std::fs::remove_file(backup_path(path, keep));
            for k in (1..keep).rev() {
                let from = backup_path(path, k);
                if from.exists() {
                    let _ = std::fs::rename(&from, backup_path(path, k + 1));
                }
            }
            let first = backup_path(path, 1);
            if std::fs::hard_link(path, &first).is_err() {
                let _ = std::fs::copy(path, &first);
            }
        }
    })
    .map_err(|e| format!("保存失败: {e}"))?;
    Ok(bytes)
}

pub fn load(path: &Path) -> Result<Document, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("读取失败: {e}"))?;
    from_owned_bytes(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_format_written_and_who_can_read_it() {
        use map_core::urban::{Building, Use};
        use map_core::LonLat;
        let mut d = Document::default();
        assert_eq!(required_format(&d), 1);
        d.urban_mut().add_building(Building::new(vec![LonLat::new(0.0, 0.0), LonLat::new(1e-4, 0.0), LonLat::new(1e-4, 1e-4)], 2, Use::Housing));
        assert_eq!(required_format(&d), 13);
        // the same number as in the saved file's header
        let bytes = to_bytes(&d).unwrap();
        assert_eq!(u32::from_le_bytes(bytes[8..12].try_into().unwrap()), required_format(&d));
        // the releases: pixel marks (11) open from 0.2.3, smooth borders and town plans from 0.3.0
        assert_eq!(oldest_release_reading(11), Some("0.2.3-alpha"));
        assert_eq!(oldest_release_reading(9), Some("0.2.2-alpha"));
        assert_eq!(oldest_release_reading(12), Some("0.3.0-alpha"));
        assert_eq!(oldest_release_reading(13), Some("0.3.0-alpha"));
        assert_eq!(oldest_release_reading(FORMAT_VERSION + 1), None);
        assert!(released_can_read(13));
        assert!(format_note(FORMAT_VERSION + 1).contains("已发布的版本都打不开"));
        assert_eq!(format_note(11), "工程格式 11");
        // the build says what it reads; no release reads more than the source
        assert!(build_description().contains(&format!("1–{FORMAT_VERSION}")), "{}", build_description());
        assert!(RELEASES.iter().all(|(_, reads)| *reads <= FORMAT_VERSION));
        assert!(RELEASES.windows(2).all(|w| w[0].1 <= w[1].1), "releases in order");
    }

    #[test]
    fn invalid_uncompressed_lengths_are_rejected() {
        let mut tiny = b"ATLASMAP\x01\0\0\0\xff\xff\xff\xff\0".to_vec();
        assert!(from_bytes(&tiny).is_err());
        tiny[12..16].copy_from_slice(&4u32.to_le_bytes());
        assert!(unpack(&tiny).is_err());

        let mut valid = to_bytes(&Document::default()).unwrap();
        let size = u32::from_le_bytes(valid[12..16].try_into().unwrap());
        valid[12..16].copy_from_slice(&(size + 1).to_le_bytes());
        assert!(unpack(&valid).is_err());
    }

    #[test]
    fn malformed_terrain_is_rejected_on_root_and_inactive_boards() {
        use map_core::terrain::Terrain;
        for (w, h, heights) in [(0, 1, vec![]), (1, 0, vec![]), (2, 2, vec![0, 1, 2])] {
            let mut bad = Document::default();
            bad.terrain = Some(Arc::new(Terrain { w, h, heights }));
            let mut parent = Document::default();
            WorldBook::edit(&mut parent).add_map(bad.clone());
            for doc in [bad, parent] {
                assert!(to_bytes(&doc).unwrap_err().contains("地形"));
                let mut bytes = MAGIC.to_vec();
                bytes.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
                let body = rmp_serde::to_vec_named(&doc).unwrap();
                bytes.extend(lz4_flex::compress_prepend_size(&body));
                assert!(from_bytes(&bytes).unwrap_err().contains("地形"));
            }
        }
    }

    /// Saving keeps the versions it replaces, newest as .bak1, up to `keep`.
    #[test]
    fn saving_keeps_backups() {
        let dir = std::env::temp_dir().join(format!("atlas_backups_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("世界.atlas");
        let mut d = map_core::sample::demo_world();
        for k in 0..5 {
            d.meta.name = format!("第 {k} 版");
            save_with_backups(&path, &d, 3).unwrap();
        }
        let name = |p: &Path| load(p).unwrap().meta.name;
        assert_eq!(name(&path), "第 4 版");
        assert_eq!((name(&backup_path(&path, 1)), name(&backup_path(&path, 2)), name(&backup_path(&path, 3))), ("第 3 版".into(), "第 2 版".into(), "第 1 版".into()));
        assert!(!backup_path(&path, 4).exists());
        // each backup is a file of its own once the save is done: a later
        // change to one leaves the project as it was
        std::fs::write(backup_path(&path, 1), b"x").unwrap();
        assert_eq!(name(&path), "第 4 版");
        // a new file that cannot be written (a full disk) turns no backup over
        let failed = crate::recovery::write_atomic_then(&path, |_| Err(std::io::Error::other("磁盘已满")), || panic!("backups turned over"));
        assert!(failed.is_err());
        assert_eq!(name(&path), "第 4 版");
        let _ = std::fs::remove_dir_all(&dir);
    }
    use map_core::{EntityKind, FaceKind, FieldKind, LonLat, Value};

    #[test]
    fn roundtrip_is_lossless() {
        let mut d = Document::new("测试世界", 3000.0);
        let sq = [LonLat::new(170.0, 0.0), LonLat::new(-175.0, 0.0), LonLat::new(-175.0, 9.0), LonLat::new(170.0, 9.0)];
        let f = d.add_ring_face(&sq, FaceKind::Land).unwrap();
        let (a, b) = d.split_face(&[LonLat::new(178.0, 0.0), LonLat::new(178.0, 9.0)]).unwrap();
        let c = d.add_entity(EntityKind::Country, "甲国");
        d.assign(a, Some(c)).unwrap();
        let fid = d.add_field("pop", "人口", FieldKind::Number, None).unwrap();
        d.set_value(c, fid, Some(1900), Some(Value::Num(12.5)));
        d.add_city(LonLat::new(179.0, 4.0), "首都");
        assert_eq!(a, f);
        let _ = b;
        let bytes = to_bytes(&d).unwrap();
        let back = from_bytes(&bytes).unwrap();
        assert_eq!(without_revs(&back), without_revs(&d));
        // fresh revisions, unique in this process
        assert!(back.topo.faces.iter().all(|(f, x)| x.rev > d.topo.faces[f].rev));
        back.topo.validate().unwrap();
        // corrupt / foreign files are rejected cleanly
        assert!(from_bytes(b"hello world, not a map").is_err());
        let mut bad = bytes.clone();
        bad[8] = 99;
        assert!(from_bytes(&bad).unwrap_err().contains("版本"));
    }

    #[test]
    fn interrupted_save_keeps_the_previous_file() {
        let dir = std::env::temp_dir().join(format!("atlas_save_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("w.atlas");
        let v1 = map_core::sample::demo_world();
        save(&path, &v1).unwrap();
        // a crash in the middle of the next save leaves a truncated temp file behind
        let mut v2 = v1.clone();
        v2.meta.name = "第二版".into();
        let full = to_bytes(&v2).unwrap();
        let partial = &full[..full.len() / 3];
        let interrupted = path.with_extension("atlas.tmp");
        std::fs::write(&interrupted, partial).unwrap();
        assert_eq!(without_revs(&load(&path).unwrap()), without_revs(&v1), "the committed file must be untouched");
        // the next save writes its own temporary file and commits successfully
        save(&path, &v2).unwrap();
        assert_eq!(without_revs(&load(&path).unwrap()), without_revs(&v2));
        assert_eq!(std::fs::read(&interrupted).unwrap(), partial);
        // a truncated project file is rejected, not half-loaded
        std::fs::write(&path, &full[..full.len() / 2]).unwrap();
        assert!(load(&path).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn default_geographic_view_survives_saving_and_reopening() {
        use map_core::{doc::HomeView, projection::Projection};
        let view = HomeView {
            projection: Projection::EqualEarth,
            central_meridian: 128.0,
            globe_latitude: 41.0,
            flat_extent: None,
        };
        let mut doc = Document::new("远洋洲", 9650.0);
        doc.home_view = Some(view);
        let reopened = from_bytes(&to_bytes(&doc).unwrap()).unwrap();
        assert_eq!(reopened.home_view, Some(view));
        doc.home_view = Some(HomeView { central_meridian: f64::NAN, ..view });
        assert!(from_bytes(&to_bytes(&doc).unwrap()).is_err());
    }
}


/// The local authoring fixture used for desktop performance testing.
pub fn ithaer_test_project() -> Option<std::path::PathBuf> {
    let name = "伊瑟尔星2897_远洋洲与伊瑟尔三国.atlas";
    let path = std::env::current_dir().ok().into_iter()
        .chain(std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf)));
    for directory in path {
        for ancestor in directory.ancestors() {
            let candidate = ancestor.join("worlds").join("ithaer-2897").join("revised").join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}
