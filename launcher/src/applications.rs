//! Taiga among the applications of this computer, with its icon. Only on Linux so far.
//!
//! What's started from there is a copy of the launcher, in `application` in the store, as the one that was downloaded may be
//! deleted. The copy starts the newest launcher like any other: see `start`.

use crate::store::Store;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub const CAN: bool = cfg!(target_os = "linux");

/// The window has this name, too, so that the desktop knows whose it is.
pub const NAME: &str = "taiga-launcher";
const PROGRAM: &str = "application/taiga-launcher";
const ICON: &str = "application/icon.png";
/// There once it has been added. From then on, only the button adds or removes it.
const ADDED: &str = "added-to-applications";
/// This program, also if its file has been deleted meanwhile.
const RUNNING: &str = "/proc/self/exe";

/// What tells the desktop of it. The store is in the `taiga` folder, next to the one for these.
fn entry(store: &Store) -> Option<PathBuf> {
    Some(store.0.parent()?.parent()?.join("applications").join(format!("{NAME}.desktop")))
}

pub fn is_there(store: &Store) -> bool {
    CAN && entry(store).is_some_and(|entry| entry.exists()) && store.0.join(PROGRAM).exists()
}

/// Add it, unless that has been done before.
pub fn add_first_time(store: &Store) -> Result<(), String> {
    if !CAN || store.0.join(ADDED).exists() { Ok(()) } else { add(store) }
}

pub fn add(store: &Store) -> Result<(), String> {
    let add = || {
        let entry = entry(store).ok_or(io::ErrorKind::NotFound)?;
        let text = describe(&store.0.join(PROGRAM), &store.0.join(ICON)).ok_or(io::ErrorKind::InvalidFilename)?;
        store.keep_copy(PROGRAM, Path::new(RUNNING))?;
        store.keep(ICON, include_bytes!("../icon.png"))?;
        fs::create_dir_all(entry.parent().expect("it's in a folder"))?;
        fs::write(entry, text)?;
        store.keep(ADDED, b"")
    };
    add().map_err(|error: io::Error| format!("Couldn't add it to your applications: {error}"))
}

pub fn remove(store: &Store) -> Result<(), String> {
    let gone = entry(store).map_or(Ok(()), fs::remove_file);
    gone.map_err(|error| format!("Couldn't remove it from your applications: {error}"))?;
    // Nothing starts it any more, so it's no harm if it stays.
    let _ = fs::remove_dir_all(store.0.join(PROGRAM).parent().expect("it's in a folder"));
    Ok(())
}

/// As in the Desktop Entry Specification. None if a path isn't text.
fn describe(program: &Path, icon: &Path) -> Option<String> {
    let (program, icon) = (program.to_str()?, icon.to_str()?);
    let mut quoted = String::new();
    for letter in program.chars() {
        match letter {
            '"' | '`' | '$' | '\\' => quoted.extend(['\\', letter]),
            '%' => quoted.push_str("%%"),
            _ => quoted.push(letter),
        }
    }
    let escaped = |text: &str| text.replace('\\', r"\\").replace('\n', r"\n");
    // It's hidden if the program is gone, by `TryExec`.
    Some(format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Taiga\n\
         Comment=Survive a taiga winter\n\
         Exec=\"{}\"\n\
         TryExec={}\n\
         Icon={}\n\
         Categories=Game;\n\
         StartupWMClass={NAME}\n",
        escaped(&quoted),
        escaped(program),
        escaped(icon),
    ))
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::store::tests::Temporary;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn it_is_added_by_itself_only_once() {
        let temporary = Temporary::new();
        let store = Store(temporary.0.0.join("taiga/launcher"));
        assert!(!is_there(&store));
        add_first_time(&store).unwrap();
        assert!(is_there(&store));
        assert!(temporary.0.0.join("applications/taiga-launcher.desktop").exists());
        let program = store.0.join(PROGRAM);
        assert_eq!(fs::read(&program).unwrap(), fs::read(std::env::current_exe().unwrap()).unwrap());
        assert_ne!(program.metadata().unwrap().permissions().mode() & 0o100, 0);

        remove(&store).unwrap();
        assert!(!is_there(&store) && !program.exists());
        add_first_time(&store).unwrap();
        assert!(!is_there(&store));
        add(&store).unwrap();
        assert!(is_there(&store));
    }

    #[test]
    fn odd_folders_are_escaped() {
        let text = describe(Path::new(r"/a b/$1%\x"), Path::new(r"/a b/\i")).unwrap();
        let has = |line: &str| assert!(text.lines().any(|each| each == line), "{line} isn't in {text}");
        has(r#"Exec="/a b/\\$1%%\\\\x""#);
        has(r"TryExec=/a b/$1%\\x");
        has(r"Icon=/a b/\\i");
    }
}
