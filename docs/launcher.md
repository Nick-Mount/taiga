# The launcher

It gets the game, keeps several versions of it, and starts the one that a server needs. It does little on purpose. How to release it: [`releasing.md`](releasing.md).

- **Its own updates:** the one that someone downloaded is never changed. It starts the newest that it has got meanwhile, and waits until that works. If it doesn't, the one before is started, and the broken one isn't tried again. This has to go on working with every launcher that's out: the rules are at the top of `launcher/src/start.rs`.
- **Versions of the game:** those whose release has the launcher's mark in its notes, which the release workflow puts there. Any of them has to know `taiga join ADDRESS`.
- **Servers:** the ones in the game's own list. It asks each which version it needs, and gets that, also if it's a release candidate. No server is built in.
- **Checks:** a download is only unpacked if it has the size and the SHA-256 that GitHub tells for it.
- **Macs:** only what a browser downloads has to be allowed by hand, so only the launcher, once.
- **Its files:** in `launcher` in the game's folder. See the top of `launcher/src/store.rs`.

## Try it out

`cargo run -p taiga-launcher`. One that isn't built as a release never updates itself. `--screenshot out.png` draws it without a window, and `--click X,Y` clicks somewhere first.

`TAIGA_RELEASES` is another place to get the list of releases from, in the way that GitHub gives it. `launcher/try.py` uses that to try out installing, updating and a broken update. CI does so on Windows, Mac and Linux for each PR that changes the launcher.
