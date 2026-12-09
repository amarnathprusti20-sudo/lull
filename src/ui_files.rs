//! Lull's own pages, built into the exe and written to %LOCALAPPDATA%\Lull\ui
//! for WebView2 to serve. Debug builds serve the repo's ui\ folder directly,
//! so a page edit only needs a restart.

use std::path::{Path, PathBuf};

const FILES: [(&str, &[u8]); 9] = [
    ("index.html", include_bytes!("../ui/index.html")),
    ("app.css", include_bytes!("../ui/app.css")),
    ("app.js", include_bytes!("../ui/app.js")),
    ("settings.html", include_bytes!("../ui/settings.html")),
    ("settings.css", include_bytes!("../ui/settings.css")),
    ("settings.js", include_bytes!("../ui/settings.js")),
    ("popup.html", include_bytes!("../ui/popup.html")),
    ("popup.css", include_bytes!("../ui/popup.css")),
    ("popup.js", include_bytes!("../ui/popup.js")),
];

pub fn install() -> PathBuf {
    if cfg!(debug_assertions) {
        let dev = Path::new(env!("CARGO_MANIFEST_DIR")).join("ui");
        if dev.is_dir() {
            return dev;
        }
    }
    let dir = crate::store::file("ui");
    for (name, bytes) in FILES {
        let path = dir.join(name);
        if std::fs::read(&path).map(|b| b != bytes).unwrap_or(true) {
            let _ = crate::store::write_atomic(&path, bytes);
        }
    }
    dir
}
