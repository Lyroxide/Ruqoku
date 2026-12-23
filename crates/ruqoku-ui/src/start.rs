//! The start screen: the jacket of the book begun last, laid open. Its obi
//! says what was written last and goes on from there; the other books, a new
//! one and the sample are on the back.

mod art;
mod burst;
mod copy;
mod cover;
mod label;
mod new_project;
mod room;
mod setting;
mod shelf;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use gpui_kit::component::{WindowExt, window_paddings};
use gpui_kit::{
    App, Context, Entity, EventEmitter, FocusHandle, IntoElement, KeyDownEvent, ParentElement, PathPromptOptions,
    Render, SharedString, Styled, Subscription, Window, div, prelude::*, size,
};

use ruqoku_core::blurb;
use ruqoku_core::i18n::Lang;
use ruqoku_core::project::{Project, WritingMode};
use ruqoku_core::recent::{Details, RecentList, RecentProject};
use ruqoku_core::rqbn::BookNumber;
use ruqoku_core::timestamp::Timestamp;
use ruqoku_editor::Translate;

use self::cover::Pose;
use self::label::Label;
use self::room::Room;
use crate::motion::Timeline;
use crate::{app, menus, theme, toolbar, widgets};

/// How long the jacket takes to arrive, and to fold away.
const ARRIVING: Duration = Duration::from_millis(1040);
const FOLDING: Duration = Duration::from_millis(480);

pub enum StartEvent {
    Created(PathBuf),
    Open(PathBuf),
    /// Opens the book at its writing history.
    History(PathBuf),
    OpenDialog,
}

/// A book the writer has had open here.
#[derive(Clone, PartialEq)]
struct Book {
    path: PathBuf,
    title: SharedString,
    chars: usize,
    opened: Timestamp,
    /// Whether its folder is where it was.
    here: bool,
    created: Option<Timestamp>,
    details: Details,
}

impl Book {
    fn new(p: &RecentProject) -> Book {
        Book {
            path: p.path.clone(),
            title: p.title.clone().into(),
            chars: p.manuscript_chars,
            opened: p.last_opened,
            here: RecentList::exists(p),
            created: p.created(),
            details: p.details.clone().unwrap_or_else(|| Details { vertical: true, ..Details::default() }),
        }
    }

    fn all(cx: &App) -> Vec<Book> {
        menus::recent(cx).projects.iter().map(Book::new).collect()
    }
}

/// The jacket is being folded away.
#[derive(Clone, Copy)]
struct Leaving {
    since: Instant,
    /// Whether the book it uncovers has its spine on the right.
    vertical: bool,
}

pub struct StartScreen {
    books: Vec<Book>,
    form: Option<new_project::NewForm>,
    focus: FocusHandle,
    arrived: Option<Instant>,
    leaving: Option<Leaving>,
    /// The number of a book begun now, on the label until there is one.
    begun: Timestamp,
    /// Whether the window had room for the front alone.
    front_only: bool,
    art: art::Art,
    _subs: Vec<Subscription>,
}

impl EventEmitter<StartEvent> for StartScreen {}

impl StartScreen {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let subs = vec![
            cx.observe_global_in::<menus::RecentMenu>(window, Self::reload),
            // A folder may have been moved or come back meanwhile.
            cx.observe_window_activation(window, |s: &mut Self, window, cx| {
                if window.is_window_active() {
                    s.reload(window, cx);
                }
            }),
        ];
        StartScreen {
            books: Book::all(cx),
            form: None,
            focus: cx.focus_handle(),
            arrived: None,
            leaving: None,
            begun: Timestamp::here(),
            front_only: false,
            art: art::Art::default(),
            _subs: subs,
        }
    }

    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let books = Book::all(cx);
        if books == self.books {
            return;
        }
        let places = |books: &[Book]| -> Vec<(PathBuf, bool)> {
            books.iter().map(|b| (b.path.clone(), b.here)).collect()
        };
        let moved = places(&books) != places(&self.books);
        self.books = books;
        // A book that is on the front now, or gone, has no column to keep the
        // keys on.
        if moved && self.on_a_button(window, cx) {
            self.restore_focus(window, cx);
        }
        cx.notify();
    }

    /// Whether the keys are on one of the obi's buttons, or in its menu.
    fn on_a_button(&self, window: &Window, cx: &App) -> bool {
        self.form.is_none() && !self.focus.is_focused(window) && self.focus.contains_focused(window, cx)
    }

    pub fn restore_focus(&self, window: &mut Window, cx: &mut App) {
        if let Some(f) = &self.form {
            f.title.update(cx, |s, cx| s.focus(window, cx));
        } else {
            self.focus.focus(window, cx);
        }
    }

    /// The title being given to a new book, while one is.
    fn typed(&self, cx: &App) -> Option<String> {
        self.form.as_ref().map(|f| f.title.read(cx).value().trim().to_owned())
    }

    /// The book on the front: the newest that can be opened.
    fn front(&self) -> Option<&Book> {
        self.books.iter().find(|b| b.here)
    }

    fn others(&self) -> Vec<Book> {
        let front = self.front().map(|b| &b.path);
        self.books.iter().filter(|b| Some(&b.path) != front).cloned().collect()
    }

    /// What the label says. None for a book that doesn't know when it was
    /// begun.
    fn label(&self) -> Option<Label> {
        let unwritten = |begun, extra| Label { number: BookNumber::new(begun), chars: 0, extra, book: None };
        match (&self.form, self.front()) {
            (Some(f), _) => Some(unwritten(f.begun, "続き")),
            (None, Some(b)) => Some(Label {
                number: BookNumber::new(b.created?),
                chars: b.chars,
                extra: blurb::extra(b.chars, &b.details.targets),
                book: Some(b.path.clone()),
            }),
            (None, None) => Some(unwritten(self.begun, "あなたの物語")),
        }
    }

    /// Goes on with the book on the front, or begins the first.
    fn carry_on(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.front().map(|b| b.path.clone()) {
            Some(path) => self.leave(StartEvent::Open(path), window, cx),
            None => self.show_new_form(window, cx),
        }
    }

    /// Folds the jacket away, then says what for.
    fn leave(&mut self, event: StartEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.leaving.is_some() {
            return;
        }
        if cx.reduce_motion() {
            return self.left(event, window, cx);
        }
        let vertical = match &event {
            StartEvent::Created(_) => self.form.as_ref().is_none_or(|f| f.mode == WritingMode::Vertical),
            StartEvent::Open(path) | StartEvent::History(path) => {
                self.books.iter().find(|b| b.path == *path).is_none_or(|b| b.details.vertical)
            }
            StartEvent::OpenDialog => true,
        };
        self.leaving = Some(Leaving { since: cx.background_executor().now(), vertical });
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(FOLDING).await;
            let _ = this.update_in(cx, |s, window, cx| s.left(event, window, cx));
        })
        .detach();
        cx.notify();
    }

    fn left(&mut self, event: StartEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.leaving = None;
        if let StartEvent::Created(_) = event {
            self.form = None;
            self.restore_focus(window, cx);
        }
        cx.emit(event);
        cx.notify();
    }

    /// Asks where the folder of a book that isn't at `lost` any more is now.
    fn find_folder(&mut self, lost: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = Some(cx.t("cover.find_folder").into());
        let asked = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(mut chosen))) = asked.await else { return };
            let Some(folder) = chosen.pop() else { return };
            let _ = this.update_in(cx, |s, window, cx| match Project::resolve(&folder) {
                Some(found) => {
                    // The column that had the keys goes.
                    s.restore_focus(window, cx);
                    menus::update_recent(cx, |recent| recent.relocate(&lost, &found));
                }
                None => window.push_notification(cx.t("open.not_a_project"), cx),
            });
        })
        .detach();
    }

    fn language(&mut self, lang: Lang, cx: &mut Context<Self>) {
        if lang != cx.lang() {
            app::set_language(lang, cx);
        }
    }

    fn on_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.leaving.is_some() {
            return;
        }
        match ev.keystroke.key.as_str() {
            "escape" if self.form.is_some() => self.cancel(window, cx),
            // With the keys on a button, Enter is that button's.
            "enter" if self.form.is_none() && !ev.keystroke.modifiers.modified() && self.focus.is_focused(window) => {
                self.carry_on(window, cx);
            }
            _ => return,
        }
        cx.stop_propagation();
    }
}

impl Render for StartScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let arrived = *self.arrived.get_or_insert_with(|| cx.background_executor().now());
        let pose = match self.leaving {
            Some(Leaving { since, vertical }) => Pose::leaving(Timeline::since(since, FOLDING, window, cx), vertical),
            None => Pose::arriving(Timeline::since(arrived, ARRIVING, window, cx)),
        };
        let (view, edges) = (window.viewport_size(), window_paddings(window));
        let view = size(view.width - edges.left - edges.right, view.height - edges.top - edges.bottom);
        let room = Room::new(view, self.form.is_some());
        // The back takes its buttons with it.
        let narrowed = std::mem::replace(&mut self.front_only, room.front_only()) != room.front_only();
        if narrowed && self.on_a_button(window, cx) {
            let focus = self.focus.clone();
            window.defer(cx, move |window, cx| focus.focus(window, cx));
        }
        div()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key_down))
            .size_full()
            .child(cover::jacket(self, room, pose, window, cx))
    }
}

/// The start screen with the window's buttons over it.
pub(crate) fn screen(start: &Entity<StartScreen>, window: &mut Window, cx: &mut App) -> impl IntoElement + use<> {
    let (j, _) = theme::jacket(cx);
    let bar = div().absolute().top_0().left_0().right_0().child(toolbar::over_jacket(&j, cx));
    // The recent projects aren't looked for on disk whenever the rest of the
    // window is drawn.
    div().relative().size_full().child(widgets::panel(start, window)).child(bar)
}
