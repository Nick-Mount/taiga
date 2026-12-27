//! What's been released, as GitHub lists it: the game as v0.8.0, and the launcher as launcher-v1.0.0.

use crate::notes::{self, Notes};
use crate::version::Version;
use serde::{Deserialize, Serialize};

/// In the notes of every release that the launcher offers. `release.yml` puts it there. What comes after it is for those who
/// download the game themselves. Releases from before the launcher don't have it.
const MARK: &str = "<!-- launcher -->";

/// A release on GitHub, with what's needed of it.
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct Listed {
    pub tag_name: String,
    /// Its title, like "taiga 0.8.0: Ecology".
    pub name: Option<String>,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub prerelease: bool,
    pub published_at: Option<String>,
    pub body: Option<String>,
    #[serde(default)]
    pub assets: Vec<Asset>,
}

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq)]
pub struct Asset {
    pub name: String,
    pub size: u64,
    /// Like sha256:1acc5d..., which GitHub works out when it's uploaded.
    pub digest: Option<String>,
    pub browser_download_url: String,
}

/// A release of the game.
#[derive(Clone, Debug, PartialEq)]
pub struct Game {
    pub version: Version,
    /// Like 2026-12-26.
    pub day: String,
    /// Like Ecology. A fix has that of the release it fixes: 0.8.1 has that of 0.8.0.
    pub name: Option<String>,
    /// What it's about, in a sentence or two. A fix without one has that of the release it fixes, too.
    pub blurb: String,
    /// Its pictures are its own, or if it has none, those of the last release before it that has.
    pub notes: Notes,
    /// For this system. None if it isn't there, or not yet.
    pub asset: Option<Asset>,
}

/// The kind of computer this is, as in the names of downloads.
pub const SYSTEM: &str = if cfg!(windows) {
    "windows"
} else if cfg!(target_os = "macos") {
    "mac"
} else {
    "linux"
};

/// The game's releases, newest first.
pub fn games(all: &[Listed], system: &str) -> Vec<Game> {
    let mut games: Vec<_> = all.iter().filter_map(|release| game(release, system)).collect();
    games.sort_by_key(|game| game.version);
    for at in 1..games.len() {
        let (before, game) = games.split_at_mut(at);
        let (before, game) = (&before[at - 1], &mut game[0]);
        if game.notes.pictures.is_empty() {
            game.notes.pictures.clone_from(&before.notes.pictures);
        }
        if game.name.is_none() && game.version.numbers[..2] == before.version.numbers[..2] {
            game.name.clone_from(&before.name);
            if game.blurb.is_empty() {
                game.blurb.clone_from(&before.blurb);
            }
        }
    }
    games.reverse();
    games
}

fn game(release: &Listed, system: &str) -> Option<Game> {
    let version = release.tag_name.strip_prefix('v')?.parse().ok()?;
    let (body, _) = release.body.as_deref()?.split_once(MARK).filter(|_| !release.draft)?;
    let name =
        release.name.as_deref().and_then(|title| title.split_once(": ")).map(|(_, name)| name.trim().to_string());
    let start = format!("taiga-{version}-{system}.");
    let asset = release.assets.iter().find(|asset| asset.name.starts_with(&start)).cloned();
    let day = release.published_at.as_deref().and_then(|at| at.get(..10)).unwrap_or_default().into();
    let notes = notes::read(body);
    let blurb = notes.blurb.iter().map(|span| span.text.as_str()).collect();
    Some(Game { version, day, name: name.filter(|name| !name.is_empty()), blurb, notes, asset })
}

/// The newest launcher, if it's newer than this one.
pub fn newer_launcher(all: &[Listed], own: Version, system: &str) -> Option<(Version, Asset)> {
    let start = format!("taiga-launcher-{system}.");
    let launchers = all.iter().filter(|release| !release.draft && !release.prerelease).filter_map(|release| {
        let version = release.tag_name.strip_prefix("launcher-v")?.parse().ok()?;
        Some((version, release.assets.iter().find(|asset| asset.name.starts_with(&start))?.clone()))
    });
    launchers.filter(|(version, _)| *version > own).max_by_key(|(version, _)| *version)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, body: &str, assets: &[&str]) -> Listed {
        let asset = |name: &&str| Asset {
            name: name.to_string(),
            size: 1,
            digest: None,
            browser_download_url: format!("https://example.org/{name}"),
        };
        Listed {
            tag_name: tag.into(),
            name: None,
            draft: false,
            prerelease: false,
            published_at: Some("2026-12-26T18:36:12Z".into()),
            body: Some(body.into()),
            assets: assets.iter().map(asset).collect(),
        }
    }

    #[test]
    fn only_games_that_came_out_with_the_launcher_are_offered() {
        let all = [
            release("v0.8.0-rc.9", "- Bears\n\n<!-- launcher -->\nUnpack it", &["taiga-0.8.0-rc.9-linux.tar.gz"]),
            release("launcher-v1.0.0", "<!-- launcher -->", &[]),
            release("v0.8.0", "<!-- launcher -->", &["taiga-0.8.0-windows.zip"]),
            release("v0.7.0", "Unpack it anywhere", &["taiga-0.7.0-linux.tar.gz"]),
        ];
        let games = games(&all, "linux");
        assert_eq!(games.iter().map(|g| g.version.to_string()).collect::<Vec<_>>(), ["0.8.0", "0.8.0-rc.9"]);
        assert!(games[0].asset.is_none() && games[1].asset.is_some());
        assert_eq!((games[1].day.as_str(), games[1].notes.rest.len()), ("2026-12-26", 1));
    }

    #[test]
    fn small_releases_keep_the_last_pictures_and_name() {
        let all = [
            ("0.10.0", "", "- Trains"),
            ("0.9.1", "taiga 0.9.1", "- Bears\n\n![b](https://b)"),
            ("0.9.0", "taiga 0.9.0: Ecology", "![a](https://a)\n![c](https://c)\n\nIce"),
            ("0.9.0-rc.1", "", ""),
        ];
        let all = all.map(|(version, title, notes)| Listed {
            name: Some(title.into()),
            ..release(&format!("v{version}"), &format!("{notes}\n\n<!-- launcher -->"), &[])
        });
        let games = games(&all, "linux");
        let names: Vec<_> = games.iter().map(|game| game.name.as_deref()).collect();
        assert_eq!(names, [None, Some("Ecology"), Some("Ecology"), None]);
        // The one of 0.9.1 is further down, so it isn't a big one.
        assert_eq!(games.iter().map(|game| &game.blurb[..]).collect::<Vec<_>>(), ["", "Ice", "Ice", ""]);
        let pictures: Vec<_> = games.iter().map(|game| game.notes.pictures.len()).collect();
        assert_eq!(pictures, [2, 2, 2, 0]);
        assert_eq!(games[1].notes.pictures[0], "https://a");
    }

    #[test]
    fn the_newest_launcher_is_only_taken_if_it_is_newer() {
        let mut all = ["launcher-v1.9.0", "launcher-v1.10.0", "v2.0.0", "launcher-v3.0.0"]
            .map(|tag| release(tag, "", &["taiga-launcher-mac.zip"]));
        all[3].prerelease = true;
        let newer = |own: &str, system| newer_launcher(&all, own.parse().unwrap(), system).map(|(v, _)| v.to_string());
        assert_eq!(newer("1.9.0", "mac").as_deref(), Some("1.10.0"));
        assert_eq!(newer("1.10.0", "mac"), None);
        assert_eq!(newer("1.9.0", "linux"), None);
    }
}
