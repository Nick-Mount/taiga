//! What the launcher shows and does. All that takes a while happens in the background, and comes back as `News`.

use crate::draw::LONGEST;
use crate::look::{self, DARK, GRAY, ICE, LIGHT_PINE, PINE, POINTED_AT, RAISED, RED, TEXT, WHITE, dots, plain};
use crate::notes::{Block, Span};
use crate::releases::{self, Asset, Game, Listed, SYSTEM};
use crate::start::{self, Up};
use crate::store::{Kind, Settings, Store};
use crate::version::Version;
use crate::web;
use egui::{Align2, Color32, Context, CursorIcon, FontId, Pos2, Rect, Response, Sense, Ui, Vec2, pos2, vec2};
use image::RgbaImage;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

/// How far things are from the window's edges, and from each other.
const EDGE: f32 = 20.0;
const GAP: f32 = 8.0;
/// The buttons at the bottom.
const TALL: f32 = 56.0;
const PLAY_WIDTH: f32 = 190.0;
/// Room for one like 0.10.0-rc.12.
const PICKER_WIDTH: f32 = 246.0;
/// A version in the list.
const ROW: f32 = 36.0;
/// How often to ask again, while it's open.
const ASKS_GITHUB: Duration = Duration::from_secs(10 * 60);
/// By then it works, also if GitHub hasn't answered yet.
const SURELY_UP: Duration = Duration::from_secs(5);

enum News {
    Releases(Result<Vec<Listed>, String>),
    Picture(String, Result<RgbaImage, String>),
    /// A picture is ready to be drawn behind everything.
    Behind(Behind),
    /// How many bytes of the download there are.
    Got(u64),
    /// The game has started, or not. With whether there may be another version installed now.
    Played(Result<(), String>),
    /// A newer launcher is there, for the next time.
    Launcher(Result<Version, String>),
}

/// A version that's on its way.
struct Busy {
    version: Version,
    got: u64,
    size: u64,
}

struct Picture {
    /// None until it's there, or if it can't be had.
    image: Option<Arc<RgbaImage>>,
    /// As big as it was last drawn.
    drawn: Option<egui::TextureHandle>,
}

/// A picture that fills the window, and the same like through frosted glass, for the panels.
struct Behind {
    at: String,
    size: [u32; 2],
    clear: egui::TextureHandle,
    frosted: egui::TextureHandle,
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
    pictures: HashMap<String, Picture>,
    behind: Option<Behind>,
    is_making_behind: bool,
    /// Whether the list of versions is open.
    is_picking: bool,
    /// How tall the notes were when they were last drawn.
    notes_height: f32,
    busy: Option<Busy>,
    error: Option<String>,
    /// Why the releases couldn't be asked for.
    offline: Option<String>,
    has_asked: bool,
    next_launcher: Option<Version>,
    asked_github: Instant,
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

fn system() -> &'static str {
    match SYSTEM {
        "windows" => "Windows",
        "mac" => "Mac",
        _ => "Linux",
    }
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
            pictures: HashMap::new(),
            behind: None,
            is_making_behind: false,
            is_picking: false,
            notes_height: 0.0,
            busy: None,
            error: None,
            offline: None,
            has_asked: false,
            next_launcher: None,
            asked_github: Instant::now(),
            is_done: false,
            news,
            tell,
            waiting: 0,
            store,
        };
        let first = image::load_from_memory(include_bytes!("../../site/pictures/rain.webp")).expect("it's a picture");
        app.pictures.insert(FIRST.into(), Picture { image: Some(Arc::new(first.into_rgba8())), drawn: None });
        app.ask_github();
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
                        picture.image = Some(Arc::new(image));
                    }
                }
                News::Behind(behind) => (self.behind, self.is_making_behind) = (Some(behind), false),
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
    fn play(&mut self, version: Version) {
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
            News::Played(got.and_then(|()| start::play(&store.program(Kind::Game, version))))
        });
    }

    pub fn show(&mut self, ui: &mut Ui) {
        self.hear();
        if self.asked_github.elapsed() > ASKS_GITHUB {
            self.ask_github();
        }
        ui.ctx().request_repaint_after(ASKS_GITHUB);
        let shown = shown(&self.games, &self.installed, self.settings.candidates);
        let is_there = |version: &Version| shown.iter().any(|game| game.version == *version);
        let selected = self.selected.filter(is_there).or_else(|| newest(&shown, &self.installed));
        let game = shown.iter().find(|game| Some(game.version) == selected);
        let window = ui.max_rect();
        self.draw_behind(ui, window, game.and_then(|game| game.picture.as_deref()).unwrap_or(FIRST));
        shadowed(ui, window.min + vec2(EDGE + 4.0, EDGE + 26.0), "TAIGA", dots(ui.ctx(), 6.0));
        let play =
            Rect::from_min_size(pos2(window.left() + EDGE, window.bottom() - EDGE - TALL), vec2(PLAY_WIDTH, TALL));
        let picker = Rect::from_min_size(play.right_top() + vec2(GAP, 0.0), vec2(PICKER_WIDTH, TALL));
        self.notes(ui, window, game);
        self.trouble(ui, play.left_top());
        self.play_button(ui, play, game);
        self.picker(ui, picker, &shown, game);
    }

    /// Something to put things on, which the picture shimmers through.
    fn panel(&self, painter: &egui::Painter, area: Rect) {
        let window = self.context.content_rect();
        match &self.behind {
            Some(behind) => {
                let at = |p: Pos2| ((p - window.min) / window.size()).to_pos2();
                painter.image(
                    behind.frosted.id(),
                    area,
                    Rect::from_min_max(at(area.min), at(area.max)),
                    Color32::WHITE,
                );
            }
            None => drop(painter.rect_filled(area, 0.0, DARK)),
        }
    }

    /// What went wrong, over the buttons.
    fn trouble(&self, ui: &Ui, buttons: Pos2) {
        let Some(trouble) = self.error.as_ref().or(self.offline.as_ref()) else { return };
        let room = PLAY_WIDTH + GAP + PICKER_WIDTH - 28.0;
        let laid_out = ui.painter().layout(trouble.clone(), plain(14.5), RED, room);
        let size = laid_out.size() + vec2(28.0, 20.0);
        let area = Rect::from_min_size((buttons - vec2(0.0, GAP + size.y)).round(), size.ceil());
        self.panel(ui.painter(), area);
        ui.painter().galley(area.min + vec2(14.0, 10.0), laid_out, RED);
    }

    fn play_button(&mut self, ui: &Ui, area: Rect, game: Option<&Game>) {
        if let Some(Busy { got, size, .. }) = &self.busy {
            let part = if *size > 0 { *got as f32 / *size as f32 } else { 1.0 };
            self.panel(ui.painter(), area);
            ui.painter().rect_filled(area.with_max_x(area.left() + (area.width() * part).round()), 0.0, PINE);
            let text = if part < 1.0 { format!("{:.0}%", part * 100.0) } else { "Starting".into() };
            ui.painter().text(area.center(), Align2::CENTER_CENTER, text, dots(ui.ctx(), 2.0), WHITE);
            return;
        }
        let ready = game.filter(|game| game.asset.is_some() || self.installed.contains(&game.version));
        self.panel(ui.painter(), area);
        let button = button_at(ui, area, "play", ready.is_some(), [PINE, LIGHT_PINE]);
        let color = if ready.is_some() { WHITE } else { GRAY };
        ui.painter().text(area.center(), Align2::CENTER_CENTER, "Play", dots(ui.ctx(), 4.0), color);
        if let Some(game) = ready.filter(|_| button.clicked()) {
            self.play(game.version);
        }
    }

    /// Which version it is, and the list to pick another from.
    fn picker(&mut self, ui: &mut Ui, area: Rect, shown: &[Game], game: Option<&Game>) {
        self.panel(ui.painter(), area);
        let button = button_at(ui, area, "picker", true, [RAISED, POINTED_AT]);
        let left = area.left() + 14.0;
        let version = self.busy.as_ref().map(|busy| busy.version).or(game.map(|game| game.version));
        let name = version.map_or("No version".into(), |version| version.to_string());
        line(ui.painter(), pos2(left, area.top() + 20.0), area.width() - 40.0, &name, dots(ui.ctx(), 2.0), WHITE);
        let state = match (game, &self.busy) {
            (_, Some(Busy { got, size, .. })) if *size > 0 => format!("{} of {}", megabytes(*got), megabytes(*size)),
            (Some(game), _) if self.installed.contains(&game.version) => "Installed".into(),
            (Some(Game { asset: Some(asset), .. }), _) => format!("{} download", megabytes(asset.size)),
            (Some(_), _) => format!("Not out for {} yet", system()),
            (None, _) if self.has_asked => "Nothing released yet".into(),
            (None, _) => "Looking...".into(),
        };
        line(ui.painter(), pos2(left, area.top() + 40.0), area.width() - 28.0, &state, plain(13.0), GRAY);
        let tip = area.right_center() - vec2(20.0, 0.0);
        for row in 0..4 {
            // Up, as that's where the list is.
            let half = 1.0 + 2.0 * row as f32;
            let step = Rect::from_center_size(tip + vec2(0.0, 2.0 * row as f32 - 12.0), vec2(2.0 * half, 2.0));
            ui.painter().rect_filled(step, 0.0, GRAY);
        }
        if button.clicked() {
            self.is_picking = !self.is_picking;
        }
        if !self.is_picking {
            return;
        }
        let most = area.top() - 2.0 * EDGE - 88.0;
        let list = (shown.len().max(1) as f32 * ROW).min(most.max(ROW));
        let size = vec2(340.0, list + 88.0);
        let place = Rect::from_min_size(pos2(area.left(), area.top() - GAP - size.y).round(), size);
        let versions =
            egui::Area::new(egui::Id::unique("versions")).order(egui::Order::Foreground).fixed_pos(place.min);
        versions.show(ui.ctx(), |ui| {
            ui.set_clip_rect(ui.ctx().content_rect());
            ui.allocate_rect(place, Sense::click());
            self.panel(ui.painter(), place);
            let rows = Rect::from_min_size(place.min + vec2(0.0, 8.0), vec2(size.x, list));
            ui.scope_builder(egui::UiBuilder::new().max_rect(rows), |ui| {
                egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    shown
                        .iter()
                        .for_each(|each| self.version(ui, each, game.is_some_and(|g| g.version == each.version)));
                });
            });
            self.about(ui, Rect::from_min_max(pos2(place.left(), rows.bottom() + 8.0), place.max));
        });
        let is_elsewhere = ui.input(|input| {
            let at = input.pointer.interact_pos().filter(|_| input.pointer.any_pressed());
            input.key_pressed(egui::Key::Escape) || at.is_some_and(|at| !place.contains(at) && !area.contains(at))
        });
        self.is_picking &= !is_elsewhere;
    }

    fn version(&mut self, ui: &mut Ui, game: &Game, is_selected: bool) {
        let (area, row) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
        let row = row.on_hover_cursor(CursorIcon::PointingHand);
        if is_selected || row.contains_pointer() || row.has_focus() {
            ui.painter().rect_filled(area, 0.0, if is_selected { POINTED_AT } else { RAISED });
        }
        let font = dots(ui.ctx(), 2.0);
        ui.painter().text(area.left_center() + vec2(16.0, 0.0), Align2::LEFT_CENTER, game.version, font, WHITE);
        if self.installed.contains(&game.version) && self.busy.is_none() {
            let remove = Rect::from_min_max(pos2(area.right() - 82.0, area.top() + 5.0), area.max - vec2(10.0, 5.0));
            let button = button_at(ui, remove, ("remove", game.version), true, [RAISED, POINTED_AT]);
            ui.painter().text(remove.center(), Align2::CENTER_CENTER, "Remove", plain(13.0), TEXT);
            if button.clicked() {
                self.error = self.store.remove(Kind::Game, game.version).err();
                self.installed = self.store.installed(Kind::Game);
                return;
            }
        } else {
            let day = day(&game.day, false);
            ui.painter().text(area.right_center() - vec2(16.0, 0.0), Align2::RIGHT_CENTER, day, plain(13.0), GRAY);
        }
        if row.clicked() {
            (self.selected, self.error, self.is_picking) = (Some(game.version), None, false);
        }
    }

    /// Under the versions: whether release candidates are shown, and which launcher this is.
    fn about(&mut self, ui: &Ui, area: Rect) {
        let top = Rect::from_min_size(area.min, vec2(area.width(), 34.0));
        let row = button_at(ui, top, "candidates", true, [Color32::TRANSPARENT, RAISED]);
        let square = Rect::from_center_size(top.left_center() + vec2(24.0, 0.0), Vec2::splat(16.0));
        ui.painter().rect_filled(square, 0.0, POINTED_AT);
        if self.settings.candidates {
            ui.painter().rect_filled(square.shrink(4.0), 0.0, WHITE);
        }
        let at = square.right_center() + vec2(10.0, 0.0);
        ui.painter().text(at, Align2::LEFT_CENTER, "Release candidates", plain(14.5), TEXT);
        if row.clicked() {
            self.settings.candidates = !self.settings.candidates;
            let kept = self.store.keep_settings(&self.settings);
            self.error = kept.err().map(|error| format!("Couldn't save that: {error}"));
        }
        let own = self.own.map_or("dev".into(), |own| own.to_string());
        let next = self.next_launcher.map(|next| format!(". {next} starts next time")).unwrap_or_default();
        let at = pos2(area.left() + 16.0, area.bottom() - 18.0);
        line(ui.painter(), at, area.width() - 32.0, &format!("Launcher {own}{next}"), plain(12.5), GRAY);
    }

    /// What's new in a release, on a card that's only as tall as it has to be.
    fn notes(&mut self, ui: &mut Ui, room: Rect, game: Option<&Game>) {
        let Some(game) = game else { return };
        let width = (room.width() * 0.4).clamp(340.0, 620.0).round();
        // In a small window, it ends above the buttons.
        let is_over_buttons = room.right() - EDGE - width < room.left() + 2.0 * EDGE + PLAY_WIDTH + GAP + PICKER_WIDTH;
        let most = room.height() - 2.0 * EDGE - if is_over_buttons { TALL + GAP } else { 0.0 };
        let area = Rect::from_min_size(
            pos2(room.right() - EDGE - width, room.top() + EDGE),
            vec2(width, self.notes_height.min(most).round()),
        );
        self.panel(ui.painter(), area);
        ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
            ui.set_clip_rect(area);
            // Each starts at its top.
            let scroll = egui::ScrollArea::vertical().id_salt(game.version.to_string()).auto_shrink(false);
            let height = scroll.show(ui, |ui| {
                egui::Frame::new().inner_margin(egui::Margin::symmetric(24, 22)).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 10.0;
                    let title = dots(ui.ctx(), 3.0);
                    let (top, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
                    ui.painter().text(top.left_center(), Align2::LEFT_CENTER, game.version, title, WHITE);
                    ui.label(egui::RichText::new(day(&game.day, true)).font(plain(13.5)).color(GRAY));
                    game.notes.iter().for_each(|block| self.block(ui, block));
                });
            });
            let height = height.content_size.y.ceil();
            if height != self.notes_height {
                self.notes_height = height;
                ui.ctx().request_repaint();
            }
        });
    }

    fn block(&mut self, ui: &mut Ui, block: &Block) {
        match block {
            Block::Heading(spans) => {
                ui.add_space(8.0);
                text(ui, spans, &dots(ui.ctx(), 2.0), WHITE);
            }
            Block::Text(spans) => text(ui, spans, &plain(15.5), TEXT),
            Block::Item(depth, spans) => {
                ui.horizontal_top(|ui| {
                    ui.add_space(18.0 * *depth as f32);
                    let (dot, _) = ui.allocate_exact_size(vec2(8.0, 19.0), Sense::hover());
                    let dot = Rect::from_center_size(dot.left_center() + vec2(3.0, 0.0), Vec2::splat(5.0));
                    ui.painter().rect_filled(dot, 0.0, GRAY);
                    ui.vertical(|ui| text(ui, spans, &plain(15.5), TEXT));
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

    /// Fill the window with a picture. It's made as big as that in the background: until it's ready, the last one stays.
    fn draw_behind(&mut self, ui: &Ui, window: Rect, at: &str) {
        self.fetch(at);
        match &self.behind {
            Some(behind) => ui.painter().image(behind.clear.id(), window, WHOLE, Color32::WHITE),
            None => ui.painter().rect_filled(window, 0.0, DARK),
        };
        let scale = ui.ctx().pixels_per_point();
        let size = pixels(window.size(), scale);
        // Until it's there, and offline, that's the last one, or the one that's always there.
        let at = match (&self.pictures[at].image, &self.behind) {
            (Some(_), _) => at,
            (None, Some(behind)) => &behind.at.clone(),
            (None, None) => FIRST,
        };
        let is_right = self.behind.as_ref().is_some_and(|behind| behind.at == at && behind.size == size);
        let Some(image) = self.pictures[at].image.clone().filter(|_| !is_right && !self.is_making_behind) else {
            return;
        };
        self.is_making_behind = true;
        let (at, context) = (at.to_string(), self.context.clone());
        self.work(move |_| {
            let clear = fit(&image, size);
            let load =
                |name: &str, image: &RgbaImage| context.load_texture(name, colors(image), egui::TextureOptions::LINEAR);
            let frosted = load("frosted", &frost(&clear, scale));
            News::Behind(Behind { at, size, clear: load("clear", &clear), frosted })
        });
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

    /// Fill this with a picture that's there, pixel by pixel, so that it's sharp.
    fn draw_picture(&mut self, ui: &Ui, area: Rect, at: &str) {
        let size = pixels(area.size(), ui.ctx().pixels_per_point());
        let Some(Picture { image: Some(image), drawn }) = self.pictures.get_mut(at) else { return };
        if drawn.as_ref().is_none_or(|drawn| drawn.resolution() != size.map(|side| side as usize)) {
            *drawn = Some(ui.ctx().load_texture(at, colors(&fit(image, size)), egui::TextureOptions::LINEAR));
        }
        if let Some(drawn) = drawn {
            ui.painter().image(drawn.id(), area, WHOLE, Color32::WHITE);
        }
    }
}

const WHOLE: Rect = Rect { min: Pos2::ZERO, max: Pos2::new(1.0, 1.0) };

fn pixels(size: Vec2, scale: f32) -> [u32; 2] {
    [size.x, size.y].map(|side| (side * scale).round().clamp(1.0, LONGEST as f32) as u32)
}

fn colors(image: &RgbaImage) -> egui::ColorImage {
    egui::ColorImage::from_rgba_unmultiplied([image.width() as usize, image.height() as usize], image)
}

/// Like through frosted glass, and dark enough for white letters.
fn frost(image: &RgbaImage, scale: f32) -> RgbaImage {
    let (width, height) = image.dimensions();
    let small = |side: u32| ((side as f32 / (28.0 * scale)).round() as u32).max(2);
    let tiny = image::imageops::thumbnail(image, small(width), small(height));
    let mut frosted = image::imageops::resize(&tiny, width, height, image::imageops::FilterType::CatmullRom);
    for pixel in frosted.pixels_mut() {
        for (channel, dark) in pixel.0.iter_mut().zip([DARK.r(), DARK.g(), DARK.b()]) {
            *channel = (f32::from(*channel) * 0.24 + f32::from(dark) * 0.76) as u8;
        }
    }
    frosted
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

/// One line with its middle at this height, cut off if there's no room.
fn line(painter: &egui::Painter, left: Pos2, room: f32, text: &str, font: FontId, color: Color32) {
    let mut job = egui::text::LayoutJob::simple(text.into(), font, color, room);
    (job.wrap.max_rows, job.wrap.break_anywhere) = (1, true);
    let laid_out = painter.layout_job(job);
    painter.galley(left - vec2(0.0, laid_out.size().y / 2.0), laid_out, color);
}

fn shadowed(ui: &Ui, left: Pos2, text: &str, font: FontId) {
    let dot = font.size / 8.0;
    let shadow = Color32::from_black_alpha(200);
    ui.painter().text(left + Vec2::splat(dot / 2.0), Align2::LEFT_CENTER, text, font.clone(), shadow);
    ui.painter().text(left, Align2::LEFT_CENTER, text, font, WHITE);
}

/// The ground of a button, in the second color while it's pointed at.
fn button_at(
    ui: &Ui,
    area: Rect,
    id: impl std::hash::Hash + std::fmt::Debug,
    can: bool,
    colors: [Color32; 2],
) -> Response {
    let button = ui.interact(area, ui.scope_id().with(id), if can { Sense::click() } else { Sense::hover() });
    let is_pointed_at = button.hovered() || button.has_focus();
    ui.painter().rect_filled(area, 0.0, if !can { RAISED } else { colors[usize::from(is_pointed_at)] });
    if can { button.on_hover_cursor(CursorIcon::PointingHand) } else { button }
}

/// Text with links in it.
fn text(ui: &mut Ui, spans: &[Span], font: &FontId, color: Color32) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for span in spans {
            let text = egui::RichText::new(&span.text).font(font.clone());
            match &span.link {
                Some(to) => drop(ui.hyperlink_to(text.color(ICE).underline(), to)),
                None => drop(ui.label(text.color(if span.is_strong { WHITE } else { color }))),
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
