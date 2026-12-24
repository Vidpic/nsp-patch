//! Looks for `prod.keys` and the patch file in the usual places.
use std::path::{Path, PathBuf};

fn beside_exe() -> Option<PathBuf> {
    // an AppImage runs from a temporary mount, the file itself is in $APPIMAGE
    let exe = std::env::var_os("APPIMAGE")
        .map(PathBuf::from)
        .or_else(|| std::env::current_exe().ok())?;
    Some(exe.parent()?.to_path_buf())
}

/// `prod.keys` beside the program or where emulators and dumping tools keep it.
pub fn keys() -> Option<PathBuf> {
    let mut places: Vec<PathBuf> = beside_exe().into_iter().collect();
    for (var, dirs) in [
        (
            "HOME",
            &[
                ".switch",
                ".config/Ryujinx/system",
                ".local/share/eden/keys",
                ".local/share/yuzu/keys",
                "Library/Application Support/Ryujinx/system",
            ][..],
        ),
        ("USERPROFILE", &[".switch"][..]),
        ("APPDATA", &["Ryujinx/system", "eden/keys", "yuzu/keys"][..]),
    ] {
        if let Some(h) = std::env::var_os(var) {
            places.extend(dirs.iter().map(|d| Path::new(&h).join(d)));
        }
    }
    places
        .into_iter()
        .map(|p| p.join("prod.keys"))
        .find(|p| p.is_file())
}

/// The file with this extension beside the program, if there is exactly one.
pub fn patch(extension: &str) -> Option<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(beside_exe()?)
        .ok()?
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| p.extension().is_some_and(|e| e == extension))
        .collect();
    if found.len() == 1 { found.pop() } else { None }
}
