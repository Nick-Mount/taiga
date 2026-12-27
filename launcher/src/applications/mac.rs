//! A copy of the app in the user's own `Applications`, which takes no administrator. Spotlight and Launchpad show what's
//! there like all others.

use crate::store::Store;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{fs, io};

const APP: &str = "Taiga.app";
/// In an app.
const PROGRAM: &str = "Contents/MacOS/taiga-launcher";
/// The app before it's added, and after it was removed: it may be what's running, and be added again.
const KEPT: &str = "application/Taiga.app";

/// The store is in `Library/Application Support/taiga` in the user's folder.
fn folder(store: &Store) -> io::Result<PathBuf> {
    Ok(store.0.ancestors().nth(4).ok_or(io::ErrorKind::NotFound)?.join("Applications"))
}

pub fn is_there(store: &Store) -> bool {
    folder(store).is_ok_and(|folder| folder.join(APP).join(PROGRAM).exists())
}

/// Many drag what they downloaded there, and don't need it twice.
pub fn is_there_by_hand(store: &Store) -> bool {
    let folders = [Some("/Applications".into()), folder(store).ok()];
    folders.into_iter().flatten().any(|folder| folder.join("Taiga Launcher.app").exists())
}

pub fn add(store: &Store) -> io::Result<()> {
    let (folder, kept) = (folder(store)?, store.0.join(KEPT));
    let own = std::env::current_exe()?;
    let own = own.ancestors().nth(3).filter(|app| app.join(PROGRAM).exists());
    match own {
        Some(own) => copy(own, &kept)?,
        None if kept.join(PROGRAM).exists() => {}
        None => return Err(io::Error::other("this launcher isn't in an app")),
    }
    fs::create_dir_all(&folder)?;
    let app = folder.join(APP);
    // If it's another app of that name, it stays, and the next step fails.
    if is_there(store) {
        fs::remove_dir_all(&app)?;
    }
    fs::rename(kept, app)
}

pub fn remove(store: &Store) -> io::Result<()> {
    let kept = store.0.join(KEPT);
    clear(&kept)?;
    fs::rename(folder(store)?.join(APP), kept)
}

/// Not that it was downloaded by a browser, or it would have to be allowed again.
fn copy(app: &Path, to: &Path) -> io::Result<()> {
    clear(to)?;
    let done = Command::new("/usr/bin/ditto").arg("--noqtn").args([app, to]).output()?;
    let problem = || io::Error::other(String::from_utf8_lossy(&done.stderr).trim().to_owned());
    done.status.success().then_some(()).ok_or_else(problem)
}

/// Have there be nothing here, in a folder that's there.
fn clear(place: &Path) -> io::Result<()> {
    if place.exists() {
        fs::remove_dir_all(place)?;
    }
    fs::create_dir_all(place.parent().expect("it's in the store"))
}
