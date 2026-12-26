//! What the launcher shows and does. All that takes a while happens in the background, and comes back as `News`.

use crate::draw::LONGEST;
use crate::look::{self, BUTTON, GRAY, POINTED_AT, RED, SIDE, SPACE, WHITE, YELLOW, dots, plain};
use crate::notes::{Block, Span};
use crate::releases::{self, Asset, Game, Listed, SYSTEM};
use crate::start::{self, Up};
use crate::store::{Kind, Settings, Store};
use crate::version::Version;
use crate::web;
use egui::{Align2, Color32, Context, CursorIcon, FontId, Pos2, Rect, Response, Sense, Ui, Vec2, pos2, vec2};
use image::RgbaImage;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant, SystemTime};
use taiga_sim::servers;

const SIDE_WIDTH: f32 = 292.0;
/// How often to ask again, while it's open.
const ASKS_GITHUB: Duration = Duration::from_secs(10 * 60);
const ASKS_SERVERS: Duration = Duration::from_secs(30);
/// By then it works, also if GitHub hasn't answered yet.
const SURELY_UP: Duration = Duration::from_secs(5);

enum News {
    Releases(Result<Vec<Listed>, String>),
    Picture(String, Result<RgbaImage, String>),
    /// What version the server at an address needs.
    Needs(String, Result<String, String>),
    /// How many bytes of the download there are.
    Got(u64),
    /// The game has started, or not. With whether there may be another version installed now.
    Played(Result<(), String>),
    /// A newer launcher is there, for the next time.
    Launcher(Result<Version, String>),
}

struct Server {
    address: String,
    name: Option<String>,
    was_joined: bool,
    /// None until it has answered.
    needs: Option<Result<String, String>>,
}

/// Whether a server can be joined, and with which version.
#[derive(PartialEq, Debug)]
enum Way {
    Asking,
    Ready(Version),
    /// It has to be downloaded first.
    Get(Version),
    No(String),
}

/// A version that's on its way.
struct Busy {
    version: Version,
    got: u64,
    size: u64,
}

struct Picture {
    /// None until it's there, or if it can't be had.
    image: Option<RgbaImage>,
    /// As big as it was last drawn.
    drawn: Option<egui::TextureHandle>,
}

pub struct App {
    context: Context,
    store: Store,
    own: Option<Version>,
    up: Up,
    started: Instant,
    settings: Settings,
    games: Vec<Game>,
    installed: Vec<Version>,
    selected: Option<Version>,
    servers_file: PathBuf,
    servers: Vec<Server>,
    typed: String,
    pictures: HashMap<String, Picture>,
    busy: Option<Busy>,
    error: Option<String>,
    /// Why the releases couldn't be asked for.
    offline: Option<String>,
    has_asked: bool,
    next_launcher: Option<Version>,
    asked_github: Instant,
    asked_servers: Instant,
    is_done: bool,
    news: Receiver<News>,
    tell: Sender<News>,
    /// How many things go on in the background.
    waiting: usize,
}

/// The one that's there if no release has a picture.
const FIRST: &str = "";

/// The games to show, newest first, with those that are installed but that GitHub hasn't told of.
fn shown(games: &[Game], installed: &[Version], candidates: bool) -> Vec<Game> {
    let mut all = games.to_vec();
    for &version in installed.iter().filter(|version| games.iter().all(|game| game.version != **version)) {
        all.push(Game { version, day: String::new(), notes: Vec::new(), picture: None, asset: None });
    }
    all.retain(|game| candidates || game.version.candidate.is_none());
    all.sort_by_key(|game| std::cmp::Reverse(game.version));
    all
}

/// The newest that can be played on this computer.
fn newest(shown: &[Game], installed: &[Version]) -> Option<Version> {
    let can = shown.iter().find(|game| game.asset.is_some() || installed.contains(&game.version));
    can.or(shown.first()).map(|game| game.version)
}

/// How to join a server that said this. Release candidates count whether they're shown or not.
fn way(needs: Option<&Result<String, String>>, games: &[Game], installed: &[Version]) -> Way {
    let needed = match needs {
        None => return Way::Asking,
        Some(Err(why)) => return Way::No(sentence(why)),
        Some(Ok(needed)) => needed,
    };
    let Ok(version) = needed.parse::<Version>() else {
        return Way::No(format!("Needs {needed}, not a release"));
    };
    if installed.contains(&version) {
        return Way::Ready(version);
    }
    match games.iter().find(|game| game.version == version) {
        Some(Game { asset: Some(_), .. }) => Way::Get(version),
        Some(_) => Way::No(format!("{version} isn't out for this computer yet")),
        None => Way::No(format!("Needs {version}, not in the launcher")),
    }
}

fn sentence(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

fn megabytes(bytes: u64) -> String {
    format!("{:.0} MB", (bytes as f64 / 1e6).max(1.0))
}

impl App {
    pub fn new(context: &Context, store: Store, up: Up) -> Self {
        look::set(context);
        let (tell, news) = channel();
        let own = start::own();
        let mut app = Self {
            context: context.clone(),
            own,
            up,
            started: Instant::now(),
            settings: store.settings(),
            games: releases::games(&store.releases(), SYSTEM),
            installed: store.installed(Kind::Game),
            selected: None,
            servers_file: servers::file(),
            servers: Vec::new(),
            typed: String::new(),
            pictures: HashMap::new(),
            busy: None,
            error: None,
            offline: None,
            has_asked: false,
            next_launcher: None,
            asked_github: Instant::now(),
            asked_servers: Instant::now(),
            is_done: false,
            news,
            tell,
            waiting: 0,
            store,
        };
        let first = image::load_from_memory(include_bytes!("../../site/pictures/rain.webp")).expect("it's a picture");
        app.pictures.insert(FIRST.into(), Picture { image: Some(first.into_rgba8()), drawn: None });
        app.ask_github();
        app.ask_servers();
        app
    }

    /// Whether the window should close.
    pub fn is_done(&self) -> bool {
        self.is_done
    }

    /// Whether something is still going on.
    pub fn is_waiting(&self) -> bool {
        self.waiting > 0
    }

    /// The launcher works, once it has shown what GitHub said.
    pub fn was_shown(&mut self) {
        if self.has_asked || self.started.elapsed() > SURELY_UP {
            self.up.tell();
        }
    }

    /// Do something in the background.
    fn work(&mut self, work: impl FnOnce(&dyn Fn(News)) -> News + Send + 'static) {
        self.waiting += 1;
        let (tell, context) = (self.tell.clone(), self.context.clone());
        std::thread::spawn(move || {
            let say = |news| {
                let _ = tell.send(news);
                context.request_repaint();
            };
            say(work(&say));
        });
    }

    fn ask_github(&mut self) {
        self.asked_github = Instant::now();
        self.work(|_| News::Releases(web::releases()));
    }

    /// Ask every server that's in the list which version it needs now.
    fn ask_servers(&mut self) {
        self.asked_servers = Instant::now();
        let listed = match servers::list(&self.servers_file) {
            Ok(listed) => listed,
            Err(error) => return self.error = Some(format!("Couldn't read your servers: {error}")),
        };
        let mut known: HashMap<_, _> = self.servers.drain(..).map(|server| (server.address, server.needs)).collect();
        for server in listed {
            let address = server.address.clone();
            self.work(move |_| {
                let needs = taiga_sim::version_needed(&address);
                News::Needs(address, needs)
            });
            self.servers.push(Server {
                // What it said before is shown until it has answered.
                needs: known.remove(&server.address).flatten(),
                was_joined: server.joined != SystemTime::UNIX_EPOCH,
                address: server.address,
                name: server.name,
            });
        }
    }

    fn hear(&mut self) {
        while let Ok(news) = self.news.try_recv() {
            if !matches!(news, News::Got(_)) {
                self.waiting -= 1;
            }
            match news {
                News::Releases(Ok(all)) => {
                    (self.has_asked, self.offline) = (true, None);
                    if let Err(error) = self.store.keep_releases(&all) {
                        self.error = Some(format!("Couldn't save the list of releases: {error}"));
                    }
                    self.games = releases::games(&all, SYSTEM);
                    self.update(&all);
                }
                News::Releases(Err(error)) => (self.has_asked, self.offline) = (true, Some(error)),
                News::Picture(at, image) => {
                    if let (Ok(image), Some(picture)) = (image, self.pictures.get_mut(&at)) {
                        picture.image = Some(image);
                    }
                }
                News::Needs(address, needs) => {
                    if let Some(server) = self.servers.iter_mut().find(|server| server.address == address) {
                        server.needs = Some(needs);
                    }
                }
                News::Got(bytes) => {
                    if let Some(busy) = &mut self.busy {
                        busy.got = bytes;
                    }
                }
                News::Played(played) => {
                    self.busy = None;
                    self.installed = self.store.installed(Kind::Game);
                    self.is_done = played.is_ok();
                    self.error = played.err();
                }
                News::Launcher(Ok(version)) => self.next_launcher = Some(version),
                // It's tried again the next time.
                News::Launcher(Err(error)) => eprintln!("Couldn't update the launcher: {error}"),
            }
        }
    }

    /// Get a newer launcher, if there's one.
    fn update(&mut self, all: &[Listed]) {
        let Some(own) = self.own else { return };
        start::tidy(&self.store, own);
        let Some((version, asset)) = releases::newer_launcher(all, own, SYSTEM) else { return };
        // Not one that has been tried, and is broken.
        if self.next_launcher == Some(version) || self.store.folder(Kind::Launcher, version).join("broken").exists() {
            return;
        }
        let store = self.store.clone();
        self.work(move |_| News::Launcher(store.install(Kind::Launcher, version, &asset, |_| {}).map(|()| version)));
    }

    /// Start this version, and get it first if it isn't there.
    fn play(&mut self, version: Version, join: Option<String>) {
        if self.busy.is_some() {
            return;
        }
        let is_installed = self.installed.contains(&version);
        let asset = self.games.iter().find(|game| game.version == version).and_then(|game| game.asset.clone());
        let asset = asset.filter(|_| !is_installed);
        if !is_installed && asset.is_none() {
            return;
        }
        self.error = None;
        self.busy = Some(Busy { version, got: 0, size: asset.as_ref().map_or(0, |asset| asset.size) });
        let store = self.store.clone();
        self.work(move |say| {
            let get = |asset: &Asset| {
                let mut told = 0;
                store.install(Kind::Game, version, asset, |got| {
                    if got - told > asset.size / 200 || got == asset.size {
                        told = got;
                        say(News::Got(got));
                    }
                })
            };
            let got = asset.as_ref().map_or(Ok(()), get);
            News::Played(got.and_then(|()| start::play(&store.program(Kind::Game, version), join.as_deref())))
        });
    }

    fn remove(&mut self, version: Version) {
        self.error = self.store.remove(Kind::Game, version).err();
        self.installed = self.store.installed(Kind::Game);
    }

    pub fn show(&mut self, ui: &mut Ui) {
        self.hear();
        if self.asked_github.elapsed() > ASKS_GITHUB {
            self.ask_github();
        }
        if self.asked_servers.elapsed() > ASKS_SERVERS {
            self.ask_servers();
        }
        ui.ctx().request_repaint_after(ASKS_SERVERS);
        let shown = shown(&self.games, &self.installed, self.settings.candidates);
        let is_there = |version: &Version| shown.iter().any(|game| game.version == *version);
        let selected = self.selected.filter(is_there).or_else(|| newest(&shown, &self.installed));
        let side = egui::Panel::left("side").exact_size(SIDE_WIDTH).resizable(false).show_separator_line(false);
        side.frame(egui::Frame::new().fill(SIDE).inner_margin(egui::Margin::symmetric(16, 20)))
            .show(ui, |ui| self.side(ui, &shown, selected));
        egui::CentralPanel::no_frame().show(ui, |ui| {
            ui.painter().rect_filled(ui.max_rect(), 0.0, SPACE);
            self.release(ui, shown.iter().find(|game| Some(game.version) == selected));
        });
    }

    fn side(&mut self, ui: &mut Ui, shown: &[Game], selected: Option<Version>) {
        let title = dots(ui.ctx(), 6.0);
        ui.label(egui::RichText::new("TAIGA").font(title));
        egui::Panel::bottom("launcher").frame(egui::Frame::NONE).show_separator_line(false).show(ui, |ui| {
            ui.add_space(8.0);
            self.about(ui);
        });
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.add_space(14.0);
            heading(ui, "Servers");
            self.servers(ui);
            ui.add_space(18.0);
            heading(ui, "Versions");
            for game in shown {
                if self.version(ui, game, selected == Some(game.version)).clicked() {
                    (self.selected, self.error) = (Some(game.version), None);
                }
            }
            if shown.is_empty() {
                small(ui, if self.has_asked { "None yet" } else { "Looking for them..." });
            }
        });
    }

    fn servers(&mut self, ui: &mut Ui) {
        let mut join = None;
        let mut forget = None;
        for server in &self.servers {
            let way = way(server.needs.as_ref(), &self.games, &self.installed);
            let (status, version) = match way {
                Way::Asking => ("Asking which version it needs...".into(), None),
                Way::Ready(version) => (version.to_string(), Some(version)),
                Way::Get(version) => (format!("Gets {version} first"), Some(version)),
                Way::No(why) => (why, None),
            };
            let name = server.name.as_deref().unwrap_or(&server.address);
            let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), 50.0), Sense::hover());
            ui.painter().rect_filled(area, 0.0, BUTTON);
            // Those they've joined are forgotten in the game, as that also has the password.
            let can_forget = !server.was_joined;
            let button = Rect::from_min_max(pos2(area.right() - 82.0, area.top()), area.max);
            let left =
                if version.is_some() { button.left() } else { area.right() - if can_forget { 24.0 } else { 0.0 } };
            let text = Rect::from_min_max(area.min + vec2(10.0, 0.0), pos2(left - 6.0, area.bottom()));
            line(ui, text.left_top() + vec2(0.0, 16.0), text.width(), name, plain(15.0), WHITE);
            line(ui, text.left_top() + vec2(0.0, 35.0), text.width(), &status, plain(12.5), GRAY);
            ui.interact(text, ui.scope_id().with(("server", &server.address)), Sense::hover())
                .on_hover_text(format!("{}\n{status}", server.address));
            if let Some(version) = version {
                let id = ui.scope_id().with(("join", &server.address));
                let font = dots(ui.ctx(), 2.0);
                if button_at(ui, button, id, "Join", font, [YELLOW, SPACE], self.busy.is_none()).clicked() {
                    join = Some((version, server.address.clone()));
                }
            } else if can_forget {
                let cross = Rect::from_center_size(pos2(area.right() - 15.0, area.center().y), Vec2::splat(24.0));
                let id = ui.scope_id().with(("forget", &server.address));
                if button_at(ui, cross, id, "x", dots(ui.ctx(), 2.0), [BUTTON, GRAY], true).clicked() {
                    forget = Some(server.address.clone());
                }
            }
        }
        if let Some((version, address)) = join {
            self.play(version, Some(address));
        }
        if let Some(address) = forget {
            self.error =
                servers::forget(&self.servers_file, &address).err().map(|e| format!("Couldn't forget it: {e}"));
            self.ask_servers();
        }
        let field = egui::TextEdit::singleline(&mut self.typed)
            .hint_text("Add one by its address")
            .font(plain(14.0))
            .margin(egui::Margin::symmetric(10, 8))
            .desired_width(f32::INFINITY);
        let is_entered = ui.add(field).lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
        if is_entered && !self.typed.trim().is_empty() {
            let added = servers::add(&self.servers_file, &self.typed);
            self.error = added.err().map(|error| format!("Couldn't add it: {error}"));
            self.typed.clear();
            self.ask_servers();
        }
    }

    fn version(&self, ui: &mut Ui, game: &Game, is_selected: bool) -> Response {
        let (area, row) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
        let row = row.on_hover_cursor(CursorIcon::PointingHand);
        if is_selected || row.hovered() || row.has_focus() {
            ui.painter().rect_filled(area, 0.0, if is_selected { POINTED_AT } else { BUTTON });
        }
        let is_installed = self.installed.contains(&game.version);
        let color = if is_installed || is_selected { WHITE } else { GRAY };
        let font = dots(ui.ctx(), 2.0);
        ui.painter().text(area.left_center() + vec2(10.0, 0.0), Align2::LEFT_CENTER, game.version, font, color);
        let day = day(&game.day, false);
        ui.painter().text(area.right_center() - vec2(10.0, 0.0), Align2::RIGHT_CENTER, day, plain(12.5), GRAY);
        row
    }

    /// At the bottom: what's set, and about the launcher itself.
    fn about(&mut self, ui: &mut Ui) {
        let before = self.settings.candidates;
        let (area, row) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
        let row = row.on_hover_cursor(CursorIcon::PointingHand);
        let square = Rect::from_center_size(area.left_center() + vec2(8.0, 0.0), Vec2::splat(16.0));
        ui.painter().rect_filled(square, 0.0, if row.hovered() || row.has_focus() { POINTED_AT } else { BUTTON });
        if before {
            ui.painter().rect_filled(square.shrink(4.0), 0.0, YELLOW);
        }
        let at = square.right_center() + vec2(8.0, 0.0);
        ui.painter().text(at, Align2::LEFT_CENTER, "Show release candidates", plain(14.0), WHITE);
        if row.clicked() {
            self.settings.candidates = !before;
            let kept = self.store.keep_settings(&self.settings);
            self.error = kept.err().map(|error| format!("Couldn't save that: {error}"));
        }
        let own = self.own.map_or("that was built here".into(), |own| own.to_string());
        let next = self.next_launcher.map(|next| format!(", and {next} the next time")).unwrap_or_default();
        small(ui, &format!("Launcher {own}{next}"));
    }

    /// The picture of a release, with what can be done with it, and its notes.
    fn release(&mut self, ui: &mut Ui, game: Option<&Game>) {
        // Each starts at its top.
        let area = egui::ScrollArea::vertical().id_salt(game.map(|game| game.version.to_string())).auto_shrink(false);
        area.show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let width = ui.available_width();
            let height = (width * 9.0 / 16.0).min(ui.ctx().content_rect().height() * 0.74).round();
            let (hero, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
            let at = game.and_then(|game| game.picture.clone()).unwrap_or_default();
            self.draw_picture(ui, hero, &at);
            shade(ui, hero);
            self.banner(ui, hero, game);
            egui::Frame::new().inner_margin(egui::Margin { left: 32, right: 32, top: 20, bottom: 32 }).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 10.0;
                for block in game.map_or(&[][..], |game| &game.notes) {
                    self.block(ui, block);
                }
            });
        });
    }

    fn banner(&mut self, ui: &mut Ui, hero: Rect, game: Option<&Game>) {
        let left = hero.left() + 32.0;
        let button = Rect::from_min_size(pos2(left, hero.bottom() - 68.0), vec2(220.0, 60.0));
        let beside = pos2(button.right() + 20.0, button.center().y);
        let room = hero.right() - 32.0 - beside.x;
        let Some(game) = game else {
            let text = match &self.offline {
                Some(error) => error,
                None if self.has_asked && !self.settings.candidates => "Nothing has been released yet",
                None if self.has_asked => "There's nothing to play yet",
                None => "Looking for the game...",
            };
            let color = if self.offline.is_some() { RED } else { WHITE };
            line(ui, button.left_center(), hero.width() - 64.0, text, plain(18.0), color);
            return;
        };
        let title = dots(ui.ctx(), 5.0);
        let above = button.top() - 20.0;
        shadowed(ui, pos2(left, above - 24.0), &game.version.to_string(), title);
        ui.painter().text(pos2(left, above - 62.0), Align2::LEFT_CENTER, day(&game.day, true), plain(15.0), WHITE);
        if let Some(Busy { version, got, size }) = &self.busy {
            let part = if *size > 0 { *got as f32 / *size as f32 } else { 1.0 };
            ui.painter().rect_filled(button, 0.0, BUTTON);
            let bar = Rect::from_min_size(button.min, vec2(button.width() * part, button.height()));
            ui.painter().rect_filled(bar, 0.0, POINTED_AT);
            let text = if part < 1.0 { format!("{:.0}%", part * 100.0) } else { "Starting".into() };
            let font = dots(ui.ctx(), 3.0);
            ui.painter().text(button.center(), Align2::CENTER_CENTER, text, font, WHITE);
            let text = if part < 1.0 { format!("Getting {version}") } else { format!("Starting {version}") };
            line(ui, beside, room, &text, plain(15.0), WHITE);
            return;
        }
        let is_installed = self.installed.contains(&game.version);
        let can_play = is_installed || game.asset.is_some();
        let id = ui.scope_id().with("play");
        let is_clicked = button_at(ui, button, id, "Play", dots(ui.ctx(), 4.0), [YELLOW, SPACE], can_play).clicked();
        let (text, color) = match (&self.error, &game.asset, &self.offline) {
            (Some(error), ..) => (error.clone(), RED),
            _ if is_installed => ("Installed".into(), WHITE),
            (_, None, _) => ("It isn't there for this computer yet".into(), WHITE),
            (_, Some(_), Some(error)) => (error.clone(), RED),
            (_, Some(asset), None) => (format!("{} to download", megabytes(asset.size)), WHITE),
        };
        let end = line(ui, beside, room, &text, plain(15.0), color);
        if is_installed && self.error.is_none() {
            let area = Rect::from_min_size(pos2(end + 12.0, beside.y - 13.0), vec2(72.0, 26.0));
            let id = ui.scope_id().with("remove");
            if button_at(ui, area, id, "Remove", plain(13.0), [BUTTON, WHITE], true).clicked() {
                self.remove(game.version);
            }
        }
        if is_clicked {
            self.play(game.version, None);
        }
    }

    fn block(&mut self, ui: &mut Ui, block: &Block) {
        match block {
            Block::Heading(spans) => {
                ui.add_space(10.0);
                let font = dots(ui.ctx(), 2.0);
                text(ui, spans, &font, YELLOW);
            }
            Block::Text(spans) => text(ui, spans, &plain(16.0), WHITE),
            Block::Item(depth, spans) => {
                ui.horizontal_top(|ui| {
                    ui.add_space(4.0 + 22.0 * *depth as f32);
                    let (dot, _) = ui.allocate_exact_size(vec2(12.0, 20.0), Sense::hover());
                    ui.painter().rect_filled(Rect::from_center_size(dot.center(), Vec2::splat(6.0)), 0.0, YELLOW);
                    ui.vertical(|ui| text(ui, spans, &plain(16.0), WHITE));
                });
            }
            Block::Picture(at) => {
                self.fetch(at);
                let size =
                    self.pictures[at].image.as_ref().map(|image| vec2(image.width() as f32, image.height() as f32));
                if let Some(size) = size {
                    let width = ui.available_width();
                    let (area, _) =
                        ui.allocate_exact_size(vec2(width, (width * size.y / size.x).round()), Sense::hover());
                    if ui.is_rect_visible(area) {
                        self.draw_picture(ui, area, at);
                    }
                }
            }
        }
    }

    /// Get a picture, the first time that it's needed.
    fn fetch(&mut self, at: &str) {
        if !self.pictures.contains_key(at) {
            self.pictures.insert(at.into(), Picture { image: None, drawn: None });
            let (store, at) = (self.store.clone(), at.to_string());
            self.work(move |_| {
                let image = store.picture(&at);
                News::Picture(at, image)
            });
        }
    }

    /// Fill this with a picture. What doesn't fit is cut off. Until it's there, and offline, that's the first one.
    fn draw_picture(&mut self, ui: &Ui, area: Rect, at: &str) {
        self.fetch(at);
        let scale = ui.ctx().pixels_per_point();
        let size = [area.width(), area.height()].map(|side| (side * scale).round().clamp(1.0, LONGEST as f32) as u32);
        let at = if self.pictures[at].image.is_some() { at } else { FIRST };
        let Some(Picture { image: Some(image), drawn }) = self.pictures.get_mut(at) else { return };
        // As big as it's shown, pixel by pixel, so that it's sharp.
        if drawn.as_ref().is_none_or(|drawn| drawn.resolution() != size.map(|side| side as usize)) {
            let fitted = fit(image, size);
            let pixels = egui::ColorImage::from_rgba_unmultiplied(size.map(|side| side as usize), &fitted);
            *drawn = Some(ui.ctx().load_texture(at, pixels, egui::TextureOptions::LINEAR));
        }
        if let Some(drawn) = drawn {
            let whole = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
            ui.painter().image(drawn.id(), area, whole, Color32::WHITE);
        }
    }
}

/// The middle of a picture that has the shape of this size, and is that big.
fn fit(image: &RgbaImage, [width, height]: [u32; 2]) -> RgbaImage {
    let (own_width, own_height) = image.dimensions();
    let scale = (own_width as f32 / width as f32).min(own_height as f32 / height as f32);
    let part = |side: u32, most: u32| ((side as f32 * scale).round() as u32).clamp(1, most);
    let (w, h) = (part(width, own_width), part(height, own_height));
    let middle = image::imageops::crop_imm(image, (own_width - w) / 2, (own_height - h) / 2, w, h);
    image::imageops::resize(&*middle, width, height, image::imageops::FilterType::Triangle)
}

/// Like "26 Dec", or with the year.
fn day(day: &str, with_year: bool) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let mut parts = day.split('-');
    let mut next = || parts.next()?.parse::<usize>().ok();
    let (Some(year), Some(month), Some(day)) = (next(), next(), next()) else { return String::new() };
    let Some(month) = month.checked_sub(1).and_then(|month| MONTHS.get(month)) else { return String::new() };
    if with_year { format!("{day} {month} {year}") } else { format!("{day} {month}") }
}

fn heading(ui: &mut Ui, text: &str) {
    let font = dots(ui.ctx(), 2.0);
    ui.label(egui::RichText::new(text).font(font).color(YELLOW));
    ui.add_space(4.0);
}

fn small(ui: &mut Ui, text: &str) {
    ui.label(egui::RichText::new(text).font(plain(12.5)).color(GRAY));
}

/// One line with its middle at this height, cut off if there's no room. Returns where it ends.
fn line(ui: &Ui, left: Pos2, room: f32, text: &str, font: FontId, color: Color32) -> f32 {
    let mut job = egui::text::LayoutJob::simple(text.into(), font, color, room);
    let is_error = color == RED;
    job.wrap.max_rows = if is_error { 3 } else { 1 };
    job.wrap.break_anywhere = !is_error;
    let laid_out = ui.painter().layout_job(job);
    let size = laid_out.size();
    ui.painter().galley(left - vec2(0.0, size.y / 2.0), laid_out, color);
    left.x + size.x
}

fn shadowed(ui: &Ui, left: Pos2, text: &str, font: FontId) {
    let dot = font.size / 8.0;
    let shadow = Color32::from_black_alpha(200);
    ui.painter().text(left + Vec2::splat(dot / 2.0), Align2::LEFT_CENTER, text, font.clone(), shadow);
    ui.painter().text(left, Align2::LEFT_CENTER, text, font, WHITE);
}

fn button_at(ui: &Ui, area: Rect, id: egui::Id, text: &str, font: FontId, colors: [Color32; 2], can: bool) -> Response {
    let sense = if can { Sense::click() } else { Sense::hover() };
    let button = ui.interact(area, id, sense);
    let [mut fill, mut color] = colors;
    if !can {
        (fill, color) = (BUTTON, GRAY);
    } else if button.hovered() || button.has_focus() {
        fill = if fill == YELLOW { Color32::WHITE } else { POINTED_AT };
    }
    ui.painter().rect_filled(area, 0.0, fill);
    ui.painter().text(area.center(), Align2::CENTER_CENTER, text, font, color);
    if can { button.on_hover_cursor(CursorIcon::PointingHand) } else { button }
}

/// The bottom of a picture goes over into what's below it, so that what's written there can be read.
fn shade(ui: &Ui, area: Rect) {
    let mut mesh = egui::Mesh::default();
    let start = area.top() + area.height() * 0.45;
    for (y, part) in [(start, 0.0), (area.top() + area.height() * 0.75, 0.45), (area.bottom(), 1.0)] {
        for x in [area.left(), area.right()] {
            mesh.colored_vertex(pos2(x, y), SPACE.gamma_multiply(part));
        }
    }
    for row in [0, 2] {
        mesh.add_triangle(row, row + 1, row + 2);
        mesh.add_triangle(row + 2, row + 1, row + 3);
    }
    ui.painter().add(mesh);
}

/// Text with links in it.
fn text(ui: &mut Ui, spans: &[Span], font: &FontId, color: Color32) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for span in spans {
            let text = egui::RichText::new(&span.text).font(font.clone());
            match &span.link {
                Some(to) => drop(ui.hyperlink_to(text.color(YELLOW).underline(), to)),
                None => drop(ui.label(text.color(if span.is_strong { YELLOW } else { color }))),
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(version: &str, has_asset: bool) -> Game {
        let asset = Asset { name: String::new(), size: 1, digest: None, browser_download_url: String::new() };
        let asset = has_asset.then_some(asset);
        Game { version: v(version), day: String::new(), notes: Vec::new(), picture: None, asset }
    }

    fn v(version: &str) -> Version {
        version.parse().unwrap()
    }

    #[test]
    fn candidates_are_hidden_unless_asked_for() {
        let games = [game("0.9.0-rc.1", true), game("0.8.0", true)];
        let versions = |candidates| {
            let shown = shown(&games, &[v("0.7.9"), v("0.8.0"), v("0.8.0-rc.3")], candidates);
            shown.iter().map(|game| game.version.to_string()).collect::<Vec<_>>()
        };
        // What's installed is there also if GitHub doesn't tell of it.
        assert_eq!(versions(false), ["0.8.0", "0.7.9"]);
        assert_eq!(versions(true), ["0.9.0-rc.1", "0.8.0", "0.8.0-rc.3", "0.7.9"]);
    }

    #[test]
    fn the_newest_that_can_be_played_is_picked() {
        // A Mac gets its download later.
        let games = [game("0.9.0", false), game("0.8.0", true), game("0.7.0", true)];
        assert_eq!(newest(&games, &[]), Some(v("0.8.0")));
        assert_eq!(newest(&games, &[v("0.9.0")]), Some(v("0.9.0")));
        assert_eq!(newest(&games[..1], &[]), Some(v("0.9.0")));
        assert_eq!(newest(&[], &[]), None);
    }

    #[test]
    fn a_server_is_joined_with_the_version_it_needs() {
        let games = [game("0.9.0-rc.1", true), game("0.8.0", false)];
        let way = |needs: &str| way(Some(&Ok(needs.into())), &games, &[v("0.7.9")]);
        assert_eq!(way("0.9.0-rc.1"), Way::Get(v("0.9.0-rc.1")));
        // Also offline, and if it's gone from GitHub.
        assert_eq!(way("0.7.9"), Way::Ready(v("0.7.9")));
        for needs in ["0.8.0", "0.6.0", "dev-1a2b3c4d", "an older one"] {
            assert!(matches!(way(needs), Way::No(_)), "{needs}");
        }
        assert_eq!(super::way(None, &games, &[]), Way::Asking);
        assert_eq!(super::way(Some(&Err("nobody's there".into())), &games, &[]), Way::No("Nobody's there".into()));
    }

    #[test]
    fn days_are_written_out() {
        assert_eq!((day("2026-12-06", false).as_str(), day("2026-12-06", true).as_str()), ("6 Dec", "6 Dec 2026"));
        assert_eq!(day("2026-13-06", true) + &day("", true), "");
    }

    #[test]
    fn pictures_are_cut_to_fit() {
        // Wider than it's shown: the sides are cut off.
        let wide =
            RgbaImage::from_fn(40, 10, |x, _| image::Rgba([if (15..25).contains(&x) { 200 } else { 0 }, 0, 0, 255]));
        let fitted = fit(&wide, [20, 20]);
        assert_eq!(fitted.dimensions(), (20, 20));
        assert!(fitted.pixels().all(|pixel| pixel.0 == [200, 0, 0, 255]));
    }
}
