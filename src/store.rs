//! Where Lull keeps its files (%LOCALAPPDATA%\Lull) and how it writes them:
//! whole-file writes, atomically, so a crash never leaves half a file.

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

pub fn root() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("Lull")
}

pub fn file(name: &str) -> PathBuf {
    root().join(name)
}

/// Write `bytes` beside `path`, then rename over it.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    fs::rename(&tmp, path)
}

/// Read JSON, falling back to `<name>.bak` (kept from the last good start)
/// when the file is missing or unreadable.
pub fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    let parse = |p: &Path| fs::read(p).ok().and_then(|b| serde_json::from_slice::<T>(&b).ok());
    if let Some(v) = parse(path) {
        let _ = fs::copy(path, path.with_extension("bak"));
        return Some(v);
    }
    if path.exists() {
        // Unreadable: set it aside rather than overwrite it.
        let _ = fs::rename(path, path.with_extension("broken"));
    }
    parse(&path.with_extension("bak"))
}

pub fn write_json<T: serde::Serialize>(path: &Path, value: &T) {
    if let Ok(bytes) = serde_json::to_vec(value) {
        let _ = write_atomic(path, &bytes);
    }
}
