//! What a request may ask for. The interface is driven by models and by
//! scripts that may come from elsewhere, and the map's own text reaches
//! the model that drives it, so every request is held to limits that keep
//! a mistaken or hostile one from harming the machine it runs on:
//!
//! - files are written only where the host allows ([`Outputs`]): never
//!   over the world that was opened, never to a device name or an
//!   alternate data stream, and with a fenced folder, never outside it
//!   (no `..`) and never over a file the session did not write itself;
//! - coordinates must be finite and on the globe, point lists, texts and
//!   tables have a size limit, and a session takes a bounded number of
//!   edits (a model caught in a loop stops);
//! - previews have a bounded number of pixels.

use crate::ApiError;
use map_core::geom::LonLat;
use serde_json::Value;
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

/// Longest name (characters).
pub const NAME: usize = 200;
/// Longest note or description (characters).
pub const NOTE: usize = 20_000;
/// Most points in one line or polygon.
pub const POINTS: usize = 100_000;
/// Largest CSV text (bytes).
pub const CSV: usize = 16 << 20;
/// Most edits in one draft.
pub const EDITS: usize = 5_000;
/// Most pixels in one preview.
pub const PIXELS: u64 = 40_000_000;

/// Where requests may write files.
#[derive(Clone, Debug, Default)]
pub enum Outputs {
    /// Wherever the request says (the host's own calls, scripts the user wrote).
    #[default]
    Anywhere,
    /// Only inside this folder, and not over files the session did not write.
    Within(PathBuf),
    /// Nowhere.
    Nowhere,
}

/// The output policy of a session and the files it has written.
#[derive(Clone, Debug, Default)]
pub struct Writes {
    pub outputs: Outputs,
    written: HashSet<PathBuf>,
    /// Files the host itself chose (a preview's scratch picture).
    allowed: HashSet<PathBuf>,
}

/// Device names Windows reserves in any folder.
fn reserved(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.as_bytes()[3].is_ascii_digit())
}

impl Writes {
    /// The file a request may write for `asked`, or why not. `source` is
    /// the world the session opened, which is never written.
    pub fn check(&self, asked: &str, source: &str) -> Result<PathBuf, ApiError> {
        let refuse = |why: &str| Err(ApiError::BadRequest(format!("不能写入“{asked}”：{why}")));
        if self.allowed.contains(Path::new(asked)) {
            return Ok(PathBuf::from(asked));
        }
        if asked.trim().is_empty() || asked.chars().any(char::is_control) {
            return refuse("路径为空或含控制字符");
        }
        let path = Path::new(asked);
        for c in path.components() {
            if let Component::Normal(part) = c {
                let part = part.to_string_lossy();
                // (a colon past the drive is an alternate data stream on NTFS)
                if part.contains(':') || reserved(&part) || part.ends_with(' ') || part.ends_with('.') {
                    return refuse("文件名不合法");
                }
            }
        }
        let path = match &self.outputs {
            Outputs::Nowhere => return refuse("此会话不允许写文件"),
            Outputs::Anywhere => path.to_path_buf(),
            Outputs::Within(root) => {
                if path.components().any(|c| matches!(c, Component::ParentDir)) {
                    return refuse("路径中不能有 ..");
                }
                let full = if path.is_absolute() { path.to_path_buf() } else { root.join(path) };
                let root = std::fs::canonicalize(root).map_err(|e| ApiError::Failed(format!("输出文件夹不可用：{e}")))?;
                let parent = full.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
                let parent = std::fs::canonicalize(parent).map_err(|_| ApiError::BadRequest(format!("不能写入“{asked}”：文件夹不存在")))?;
                if !parent.starts_with(&root) {
                    return refuse("只能写在服务器的输出文件夹之内（给出其中的相对路径）");
                }
                let full = parent.join(full.file_name().ok_or_else(|| ApiError::BadRequest("缺少文件名".into()))?);
                if full.exists() && !self.written.contains(&full) {
                    return refuse("文件已存在，且不是本会话写的；请另选文件名");
                }
                full
            }
        };
        // never over the world that was opened
        let same = std::fs::canonicalize(&path).ok().zip(std::fs::canonicalize(source).ok()).is_some_and(|(a, b)| a == b);
        if same || path.as_os_str() == source {
            return refuse("不能覆盖原来的世界");
        }
        Ok(path)
    }

    /// Let a file the host chose be written whatever the fence.
    pub fn allow(&mut self, path: &Path) {
        self.allowed.insert(path.to_path_buf());
    }

    /// Note that the session wrote `path` (it may write it again).
    pub fn wrote(&mut self, path: &Path) {
        if let Ok(p) = std::fs::canonicalize(path) {
            self.written.insert(p);
        }
        self.written.insert(path.to_path_buf());
    }
}

/// A point on the globe from a request, or why not.
pub fn lonlat(lon: f64, lat: f64) -> Result<LonLat, ApiError> {
    if !lon.is_finite() || !lat.is_finite() || lat.abs() > 90.0 || lon.abs() > 720.0 {
        return Err(ApiError::BadRequest(format!("坐标 [{lon}, {lat}] 无效：经度须有限（±720 内），纬度在 ±90 内")));
    }
    Ok(LonLat::new(lon, lat))
}

/// A list of points `[[lon, lat], …]` under `k`.
pub fn points(v: &Value, k: &str) -> Result<Vec<LonLat>, ApiError> {
    let arr = v.get(k).and_then(Value::as_array).ok_or_else(|| ApiError::BadRequest(format!("缺少点列 {k}：[[经度, 纬度], …]")))?;
    if arr.len() > POINTS {
        return Err(ApiError::BadRequest(format!("{k} 的点数 {} 超过上限 {POINTS}", arr.len())));
    }
    arr.iter()
        .map(|p| match p.as_array().map(|a| (a.first().and_then(Value::as_f64), a.get(1).and_then(Value::as_f64))) {
            Some((Some(lon), Some(lat))) => lonlat(lon, lat),
            _ => Err(ApiError::BadRequest(format!("{k} 中的点应为 [经度, 纬度]"))),
        })
        .collect()
}

/// A text with no control characters (line breaks allowed in notes), at most `max` characters.
pub fn text(s: &str, k: &str, max: usize) -> Result<String, ApiError> {
    if s.chars().count() > max {
        return Err(ApiError::BadRequest(format!("{k} 超过 {max} 个字符")));
    }
    if s.chars().any(|c| c.is_control() && !(max >= NOTE && matches!(c, '\n' | '\t'))) {
        return Err(ApiError::BadRequest(format!("{k} 含控制字符")));
    }
    Ok(s.to_string())
}

/// A required name under `k`.
pub fn name(args: &Value, k: &str) -> Result<String, ApiError> {
    let s = args.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).ok_or_else(|| ApiError::BadRequest(format!("缺少文字参数 {k}")))?;
    text(s, k, NAME)
}

/// An optional text under `k` (empty when absent).
pub fn optional_text(args: &Value, k: &str, max: usize) -> Result<String, ApiError> {
    args.get(k).and_then(Value::as_str).map_or(Ok(String::new()), |s| text(s, k, max))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_outside_the_folder_or_over_others_files_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let mut w = Writes { outputs: Outputs::Within(dir.path().into()), ..Default::default() };
        let world = dir.path().join("world.atlas");
        std::fs::write(&world, b"x").unwrap();
        let source = world.display().to_string();
        assert!(w.check("out.atlas", &source).is_ok());
        assert!(w.check("../out.atlas", &source).is_err());
        assert!(w.check("world.atlas", &source).is_err());
        assert!(w.check("NUL.png", &source).is_err());
        assert!(w.check("a.png:stream", &source).is_err());
        let elsewhere = tempfile::tempdir().unwrap();
        assert!(w.check(&elsewhere.path().join("x.png").display().to_string(), &source).is_err());
        // a file already there: not unless this session wrote it
        let other = dir.path().join("other.png");
        std::fs::write(&other, b"x").unwrap();
        assert!(w.check("other.png", &source).is_err());
        let mine = w.check("mine.png", &source).unwrap();
        std::fs::write(&mine, b"x").unwrap();
        w.wrote(&mine);
        assert!(w.check("mine.png", &source).is_ok());
        assert!(Writes { outputs: Outputs::Nowhere, ..Default::default() }.check("a.png", &source).is_err());
    }

    #[test]
    fn coordinates_and_texts_are_bounded() {
        assert!(lonlat(f64::NAN, 0.0).is_err());
        assert!(lonlat(f64::INFINITY, 0.0).is_err());
        assert!(lonlat(10.0, 91.0).is_err());
        assert!(lonlat(-179.0, -89.0).is_ok());
        assert!(text(&"字".repeat(NAME + 1), "name", NAME).is_err());
        assert!(text("a\u{0007}b", "name", NAME).is_err());
        assert!(text("第一行\n第二行", "note", NOTE).is_ok());
        assert!(text("第一行\n第二行", "name", NAME).is_err());
    }
}
