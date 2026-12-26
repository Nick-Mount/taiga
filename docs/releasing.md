# Releasing

## The game

On GitHub, Actions → Release → Run workflow, and type in a new version, like `0.8.0`, or `0.8.0-rc.1` for a release candidate. It builds and publishes the game, and the server and the site as containers. The Mac download is added once that's built.

What's new goes in `news`, in Markdown. The launcher shows it. Pictures in it are in-game shots of what's new, and can be any that are in the repo:

```
![Northern lights over the house](site/pictures/lights.webp)

The sky is worth going out for now.

- Water around blocks freezes too

![Ice around a pier](docs/screenshots/bank.png)
```

A picture at the very start is the big one at the top, and best 2560 × 1440. Its bottom is under the version and the button. A small release can do without: it keeps the last one. Pictures can still be added on the release's page later, also by pasting them.

## The launcher

Actions → Launcher → Run workflow, with a new version, like `1.0.0`. Everyone's launcher gets it by itself the next time they open it, and uses it the time after that. How it works: [`launcher.md`](launcher.md).

The website offers the newest launcher that there is when the site is built, which each release of the game does.
