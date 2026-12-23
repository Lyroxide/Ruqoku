//! The start screen, book numbers and a new project.

use std::cell::RefCell;

use super::*;
use gpui_kit::{Pixels, Subscription, VisualTestContext};
use ruqoku_core::recent::{Details, RecentList};
use ruqoku_core::rqbn::{BookNumber, price_code};
use ruqoku_core::settings::ThemeChoice;
use ruqoku_core::theme::BuiltIn;
use ruqoku_core::timestamp::Timestamp;
use ruqoku_ui::menus;
use ruqoku_ui::start::{StartEvent, StartScreen};

/// How long the jacket may take to fold away, and more.
const FOLDED: Duration = Duration::from_millis(600);

/// The start screen in a window of its own, and what it has asked for.
struct Cover {
    window: AnyWindowHandle,
    start: Entity<StartScreen>,
    asked: Rc<RefCell<Vec<String>>>,
    _sub: Subscription,
}

/// An interface in English, where nothing moves if it is to be `still`.
fn ready(cx: &mut TestAppContext, still: bool) {
    cx.update(|cx| {
        install(AppSettings { language: Some(Lang::En), ..AppSettings::default() }, cx);
        cx.set_reduce_motion(still);
    });
}

fn book(dir: &Path, title: &str) -> PathBuf {
    Project::create(dir, title, Template::Blank, WritingMode::Vertical, Lang::Ja).unwrap()
}

fn begun(root: &Path) -> Timestamp {
    let project = Project::open_unlocked(root, Lang::En).unwrap();
    project.manifest().created.expect("when it was begun")
}

fn number(root: &Path) -> BookNumber {
    BookNumber::new(begun(root))
}

/// Lists these books, the one opened last first.
fn shelve(cx: &mut TestAppContext, books: &[(&Path, &str, usize)]) {
    let mut recent = RecentList::default();
    for (path, title, chars) in books.iter().rev() {
        recent.touch(path, title, Some(*chars));
    }
    list(cx, &recent);
}

fn list(cx: &mut TestAppContext, recent: &RecentList) {
    cx.update(|cx| menus::set_recent(recent, cx));
}

fn jacket(cx: &mut TestAppContext, width: f32, height: f32) -> Cover {
    let mut made = None;
    let window = cx.open_window(size(px(width), px(height)), |window, cx| {
        let start = cx.new(|cx| StartScreen::new(window, cx));
        made = Some(start.clone());
        // What the screen has to say goes through the window's root.
        gpui_kit::base::Root::new(start, window, cx)
    });
    let start = made.expect("the start screen");
    let asked = Rc::new(RefCell::new(Vec::new()));
    let heard = asked.clone();
    let sub = cx.update(|cx| {
        cx.subscribe(&start, move |_, ev: &StartEvent, _| {
            heard.borrow_mut().push(match ev {
                StartEvent::Created(p) => format!("created {}", p.display()),
                StartEvent::Open(p) => format!("open {}", p.display()),
                StartEvent::History(p) => format!("history {}", p.display()),
                StartEvent::OpenDialog => "dialog".to_owned(),
            });
        })
    });
    let cover = Cover { window: window.into(), start, asked, _sub: sub };
    VisualTestContext::from_window(cover.window, cx).simulate_accessibility_activation();
    cover.with(cx, |w, _| w.activate_window());
    cover.focus(cx);
    cover
}

impl Cover {
    fn with<R>(&self, cx: &mut TestAppContext, f: impl FnOnce(&mut Window, &mut App) -> R) -> R {
        cx.update_window(self.window, |_, window, cx| f(window, cx)).unwrap()
    }

    fn settle(&self, cx: &mut TestAppContext) {
        for _ in 0..3 {
            cx.run_until_parked();
            self.with(cx, frame);
        }
    }

    /// Gives the keys to the screen, or to the title of the book being named.
    fn focus(&self, cx: &mut TestAppContext) {
        self.with(cx, |w, cx| self.start.update(cx, |s, cx| s.restore_focus(w, cx)));
        self.settle(cx);
    }

    fn name_a_book(&self, cx: &mut TestAppContext) {
        self.with(cx, |w, cx| self.start.update(cx, |s, cx| s.show_new_form(w, cx)));
        self.settle(cx);
    }

    fn bounds(&self, cx: &mut TestAppContext, selector: &str) -> Option<Bounds<Pixels>> {
        let selector: &'static str = Box::leak(selector.to_owned().into_boxed_str());
        VisualTestContext::from_window(self.window, cx).debug_bounds(selector)
    }

    fn shown(&self, cx: &mut TestAppContext, selector: &str) -> bool {
        self.bounds(cx, selector).is_some()
    }

    fn click(&self, cx: &mut TestAppContext, selector: &str) {
        let position = self.bounds(cx, selector).unwrap_or_else(|| panic!("{selector} is not shown")).center();
        let (button, modifiers) = (MouseButton::Left, Modifiers::default());
        self.with(cx, |w, cx| {
            let down = MouseDownEvent { button, position, modifiers, click_count: 1, first_mouse: false };
            w.dispatch_event(down.to_platform_input(), cx);
        });
        self.settle(cx);
        self.with(cx, |w, cx| {
            let up = MouseUpEvent { button, position, modifiers, click_count: 1 };
            w.dispatch_event(up.to_platform_input(), cx);
        });
        self.settle(cx);
    }

    fn press(&self, cx: &mut TestAppContext, keys: &str) {
        press_in(cx, self.window, keys);
        self.settle(cx);
    }

    fn write(&self, cx: &mut TestAppContext, text: &str) {
        for c in text.chars() {
            let c = c.to_string();
            self.with(cx, |w, cx| {
                let Ok(mut key) = Keystroke::parse_with_os(&c, cx.platform_info().os) else {
                    panic!("bad keystroke {c}")
                };
                key.key_char = Some(c.clone());
                w.dispatch_keystroke(key, cx);
                frame(w, cx);
            });
        }
        self.settle(cx);
    }

    /// Chooses the last of these from the menu that is open, where they are
    /// what can be chosen from its top.
    fn choose(&self, cx: &mut TestAppContext, entries: &[&str]) {
        self.reads(cx, entries);
        self.press(cx, vec!["down"; entries.len()].join(" ").as_str());
        self.press(cx, "enter");
    }

    fn tree(&self, cx: &mut TestAppContext) -> String {
        self.settle(cx);
        self.with(cx, |w, _| w.debug_a11y_tree_json()).expect("a tree")
    }

    /// Whether all of these are there for a screen reader, to the letter.
    fn reads(&self, cx: &mut TestAppContext, texts: &[&str]) {
        let tree = self.tree(cx);
        for text in texts {
            assert!(tree.contains(&format!("\"{text}\"")), "nothing reads {text:?}");
        }
    }

    /// What was asked for since this was last looked at.
    fn asked(&self) -> Vec<String> {
        self.asked.take()
    }
}

fn opens(root: &Path) -> Vec<String> {
    vec![format!("open {}", root.display())]
}

#[gpui::test]
fn before_the_first_book_the_cover_invites_to_begin_one(cx: &mut TestAppContext) {
    ready(cx, true);
    shelve(cx, &[]);
    let cover = jacket(cx, 1280.0, 820.0);
    let of_the_book = ["cover", "cover-number", "start-new", "start-open", "start-sample"];
    let of_the_app = ["start-guide", "start-settings", "start-language"];
    for part in of_the_book.iter().chain(&of_the_app) {
        assert!(cover.shown(cx, part), "{part}");
    }
    for part in ["cover-open", "cover-title", "start-more", "cover-more", "new-project"] {
        assert!(!cover.shown(cx, part), "{part}");
    }
    let printed = ["日本語の物語を書くための場所", "さあ、最初の一行を。", "あなたの新刊です。"];
    cover.reads(cx, &printed);
    cover.reads(cx, &["New project", "Open project", "Try the sample", "User guide", "Settings"]);

    cover.press(cx, "enter");
    assert!(cover.shown(cx, "new-project"), "Enter begins the first book");
    cover.press(cx, "escape");
    assert!(!cover.shown(cx, "new-project"));
    assert_eq!(cover.asked(), [""; 0]);
    cover.click(cx, "start-open");
    assert_eq!(cover.asked(), ["dialog"]);
}

#[gpui::test]
fn the_cover_goes_on_with_the_book_opened_last(cx: &mut TestAppContext) {
    ready(cx, true);
    let dir = tempfile::TempDir::new().unwrap();
    let (light, slope) = (book(dir.path(), "灯台"), book(dir.path(), "坂道"));
    let (sea, gone) = (dir.path().join("海"), dir.path().join("霧"));
    let mut recent = RecentList::default();
    for (path, title, chars) in [(&gone, "霧", 3), (&slope, "坂道", 0), (&light, "灯台", 1783), (&sea, "海", 7)] {
        recent.touch(path, title, Some(chars));
    }
    let details = Details {
        created: Some(begun(&light)),
        last_line: "霧の向こうで、鐘が鳴った。".into(),
        place: "第一章・港".into(),
        vertical: true,
        ..Details::default()
    };
    recent.update_details(&light, details);
    list(cx, &recent);
    let cover = jacket(cx, 1520.0, 990.0);
    let column = |path: &Path| format!("recent-{}", path.display());

    let said = ["Keep writing: 灯台", "ここまで1,783字", "「霧の向こうで、鐘が鳴った。」", "第一章・港"];
    cover.reads(cx, &said);
    cover.reads(cx, &[&format!("This book's number: {}", number(&light))]);
    assert!(!cover.shown(cx, &column(&light)), "the front's book isn't on the back as well");
    cover.press(cx, "enter");
    assert_eq!(cover.asked(), opens(&light));
    cover.click(cx, "cover-title");
    cover.click(cx, "cover-open");
    assert_eq!(cover.asked(), [opens(&light), opens(&light)].concat());
    cover.click(cx, &column(&slope));
    assert_eq!(cover.asked(), opens(&slope));

    // Books whose folders are gone stay on the list until told where to go.
    cover.click(cx, &column(&gone));
    cover.reads(cx, &[&format!("Folder not found: {}", gone.display())]);
    cover.choose(cx, &["Find the folder…", "Remove from list"]);
    assert!(!cover.shown(cx, &column(&gone)));
    cover.click(cx, &column(&sea));
    cover.choose(cx, &["Find the folder…"]);
    let elsewhere = dir.path().join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    let found = book(&elsewhere, "海");
    cx.simulate_path_prompt_response(move |options| {
        assert!(options.directories && !options.files && !options.multiple);
        Some(vec![found])
    });
    cover.reads(cx, &["Keep writing: 海", "ここまで7字"]);
    assert!(cover.shown(cx, &column(&light)));
    assert_eq!(cover.asked(), [""; 0]);
}

#[gpui::test]
fn a_narrow_window_has_the_back_in_a_menu(cx: &mut TestAppContext) {
    ready(cx, true);
    let dir = tempfile::TempDir::new().unwrap();
    let (light, slope) = (book(dir.path(), "灯台"), book(dir.path(), "坂道"));
    shelve(cx, &[(&light, "灯台", 1783), (&slope, "坂道", 20)]);
    let cover = jacket(cx, 700.0, 620.0);
    for part in ["cover-number", "start-new", "start-open", "start-sample"] {
        assert!(!cover.shown(cx, part), "{part}");
    }
    cover.click(cx, "cover-more");
    cover.reads(cx, &["Save the barcode as an image…", "Writing history"]);
    let entries = ["坂道", "Remove from list", "New project", "Open project", "Try the sample", "Copy the number"];
    cover.choose(cx, &entries);
    let copied = cx.read_from_clipboard().and_then(|c| c.text());
    assert_eq!(copied, Some(number(&light).to_string()));
    cover.click(cx, "cover-more");
    cover.choose(cx, &entries[..1]);
    assert_eq!(cover.asked(), opens(&slope));
    cover.click(cx, "cover-more");
    cover.choose(cx, &entries[..4]);
    assert_eq!(cover.asked(), ["dialog"]);
    cover.click(cx, "cover-more");
    cover.choose(cx, &entries[..3]);
    assert!(cover.shown(cx, "new-project"));
}

/// Another window opens the book whose column has the keys, so that it is on
/// the front now and has no column any more.
#[gpui::test]
fn enter_goes_on_with_the_front_after_the_list_has_changed(cx: &mut TestAppContext) {
    ready(cx, true);
    let dir = tempfile::TempDir::new().unwrap();
    let (light, slope) = (book(dir.path(), "灯台"), book(dir.path(), "坂道"));
    shelve(cx, &[(&light, "灯台", 1783), (&slope, "坂道", 20)]);
    let cover = jacket(cx, 1520.0, 990.0);
    let (mut front, mut other) = (&light, &slope);
    for tabs in 1..=8 {
        cover.press(cx, vec!["tab"; tabs].join(" ").as_str());
        (front, other) = (other, front);
        shelve(cx, &[(front, "一", 1), (other, "二", 2)]);
        cover.settle(cx);
        cover.press(cx, "enter");
        assert_eq!(cover.asked(), opens(front), "after {tabs} tabs");
    }
}

#[gpui::test]
fn books_without_a_column_are_counted_in_the_last(cx: &mut TestAppContext) {
    ready(cx, true);
    let gone: Vec<(PathBuf, String)> =
        (1..=14).map(|n| (PathBuf::from(format!("/no/such/folder/{n}")), format!("第{n}巻"))).collect();
    let books: Vec<(&Path, &str, usize)> = gone.iter().map(|(p, t)| (p.as_path(), t.as_str(), 0)).collect();
    shelve(cx, &books);
    let cover = jacket(cx, 1280.0, 820.0);
    assert!(cover.shown(cx, "start-new"), "a list of lost books alone leaves the front to a new one");
    let columns: Vec<bool> =
        gone.iter().map(|(path, _)| cover.shown(cx, &format!("recent-{}", path.display()))).collect();
    let shown = columns.iter().take_while(|shown| **shown).count();
    assert!((1..14).contains(&shown), "{shown} columns");
    assert!(columns[shown..].iter().all(|shown| !shown), "the newest are the ones shown");
    cover.reads(cx, &[&format!("{} more books", 14 - shown)]);
    cover.click(cx, "start-more");
    cover.reads(cx, &[&gone[shown].1]);
}

#[gpui::test]
fn a_new_book_is_named_on_its_cover(cx: &mut TestAppContext) {
    ready(cx, true);
    shelve(cx, &[]);
    let dir = tempfile::TempDir::new().unwrap();
    let cover = jacket(cx, 1280.0, 820.0);
    cover.click(cx, "start-new");
    cover.click(cx, "new-choose");
    let chosen = dir.path().to_path_buf();
    cx.simulate_path_prompt_response(move |_| Some(vec![chosen]));
    cover.settle(cx);
    cover.focus(cx);
    cover.press(cx, "enter");
    cover.reads(cx, &["Enter a title"]);

    cover.write(cx, "Lighthouse");
    let folder = dir.path().join("Lighthouse");
    let shown = ruqoku_core::settings::paths::shown(&folder);
    cover.reads(cx, &["Lighthouse", &shown]);
    let tree = cover.tree(cx);
    assert!(!tree.contains("Enter a title"), "it has one now");
    assert_eq!(cover.asked(), [""; 0]);
    cover.press(cx, "enter");
    assert_eq!(cover.asked(), [format!("created {}", folder.display())]);
    let number = number(&folder);
    assert!(tree.contains(&format!("This book's number: {number}")), "{number} was on the label");
    assert!(!cover.shown(cx, "new-project"));
}

/// The jacket is folded away before the book is opened, once, and electronic
/// paper has no time for it.
#[gpui::test]
fn the_jacket_folds_away_before_the_book_opens(cx: &mut TestAppContext) {
    ready(cx, false);
    let dir = tempfile::TempDir::new().unwrap();
    let light = book(dir.path(), "灯台");
    shelve(cx, &[(&light, "灯台", 1783)]);
    let cover = jacket(cx, 1280.0, 820.0);
    let wait = |cx: &mut TestAppContext, time: Duration| {
        cx.executor().advance_clock(time);
        cover.settle(cx);
    };
    // It can be left while it is still arriving.
    wait(cx, Duration::from_millis(300));
    cover.press(cx, "enter");
    wait(cx, Duration::from_millis(100));
    cover.press(cx, "enter");
    assert_eq!(cover.asked(), [""; 0]);
    wait(cx, FOLDED);
    assert_eq!(cover.asked(), opens(&light));
    wait(cx, FOLDED);
    assert_eq!(cover.asked(), [""; 0]);

    wear(cx, BuiltIn::Eink, false);
    cover.settle(cx);
    cover.press(cx, "enter");
    assert_eq!(cover.asked(), opens(&light));
}

fn wear(cx: &mut TestAppContext, theme: BuiltIn, dark: bool) {
    cx.update(|cx| {
        cx.global_mut::<EditorConfig>().update_settings(|s| {
            s.theme = if dark { ThemeChoice::Dark } else { ThemeChoice::Light };
            s.wear(theme.id(), dark);
        });
        ruqoku_ui::theme::apply(None, cx);
    });
}

#[gpui::test]
fn the_label_says_what_the_number_is_and_gives_it_away(cx: &mut TestAppContext) {
    ready(cx, true);
    let dir = tempfile::TempDir::new().unwrap();
    let light = book(dir.path(), "灯台");
    shelve(cx, &[(&light, "灯台", 1783)]);
    let cover = jacket(cx, 1280.0, 820.0);
    let number = number(&light);
    let entries = ["Copy the number", "Save the barcode as an image…", "Writing history"];

    cover.click(cx, "cover-number");
    let tree = cover.tree(cx);
    assert!(tree.contains(&format!("{number}. The number is the moment you began this book:")));
    cover.choose(cx, &entries[..1]);
    assert_eq!(cx.read_from_clipboard().and_then(|c| c.text()), Some(number.to_string()));

    cover.click(cx, "cover-number");
    cover.choose(cx, &entries[..2]);
    let picture = dir.path().join("number.svg");
    let to = picture.clone();
    cx.simulate_new_path_selection(move |_| Some(to));
    cover.settle(cx);
    let saved = fs::read_to_string(picture).unwrap();
    for code in [number.code(), price_code(1783)] {
        assert!(saved.contains(&format!(">{code}<")), "{code} is under its bars");
    }

    cover.click(cx, "cover-number");
    cover.choose(cx, &entries);
    assert_eq!(cover.asked(), [format!("history {}", light.display())]);
}

#[gpui::test]
fn nothing_on_the_jacket_is_cut_off_in_a_window_of_any_size(cx: &mut TestAppContext) {
    ready(cx, true);
    let dir = tempfile::TempDir::new().unwrap();
    let slope = book(dir.path(), "坂道");
    let titles =
        ["夜明けの灯台守　〜霧の港で待つひと〜", "The Lighthouse Keeper's Daughter and the Northern Sea in Winter"];
    let books = titles.map(|title| (book(dir.path(), title), title));
    let sizes = [(2560.0, 1440.0), (1520.0, 990.0), (1280.0, 820.0), (1000.0, 700.0), (960.0, 600.0), (700.0, 620.0)];
    for ((long, title), (width, height)) in books.iter().flat_map(|book| sizes.map(|size| (book, size))) {
        // The list is longer than the back is wide.
        let lost: Vec<PathBuf> = (1..=18).map(|n| PathBuf::from(format!("/no/such/folder/{n}"))).collect();
        let mut listed = vec![(long.as_path(), *title, 94_429), (slope.as_path(), *title, 1_234_567)];
        listed.extend(lost.iter().map(|path| (path.as_path(), *title, 20)));
        shelve(cx, &listed);
        let cover = jacket(cx, width, height);
        let inside = |cx: &mut TestAppContext, parts: &[&str]| {
            for part in parts {
                let b = cover.bounds(cx, part).unwrap_or_else(|| panic!("no {part} at {width} by {height}"));
                let fits = b.left() >= px(-0.5)
                    && b.top() >= px(-0.5)
                    && b.right() <= px(width + 0.5)
                    && b.bottom() <= px(height + 0.5);
                assert!(fits, "{part} at {width} by {height}: {b:?}");
            }
        };
        inside(cx, &["cover-title", "cover-open", "start-guide", "start-settings", "start-language"]);
        let (named, open) = (cover.bounds(cx, "cover-title").unwrap(), cover.bounds(cx, "cover-open").unwrap());
        assert!(named.left() >= open.right() - px(0.5), "{named:?} over {open:?} at {width} by {height}");
        if width < 860.0 {
            inside(cx, &["cover-more"]);
        } else {
            inside(cx, &["cover-number", "start-new", "start-open", "start-sample", "start-more"]);
            let (new, more) = (cover.bounds(cx, "start-new").unwrap(), cover.bounds(cx, "start-more").unwrap());
            assert!(more.left() >= new.right() - px(0.5), "{more:?} over {new:?} at {width} by {height}");
        }
        cover.name_a_book(cx);
        inside(cx, &["new-title", "new-choose", "new-cancel", "new-create"]);
        cover.with(cx, |w, _| w.remove_window());
    }
}

/// Each theme prints a pattern of its own on the jacket.
#[gpui::test]
fn every_theme_has_a_jacket_in_the_light_and_in_the_dark(cx: &mut TestAppContext) {
    ready(cx, true);
    let dir = tempfile::TempDir::new().unwrap();
    let light = book(dir.path(), "灯台");
    shelve(cx, &[(&light, "灯台", 1783)]);
    let cover = jacket(cx, 1280.0, 820.0);
    for theme in BuiltIn::ALL {
        for dark in [false, true] {
            wear(cx, theme, dark);
            cover.settle(cx);
            assert!(cover.shown(cx, "cover-open"), "{theme:?}, dark: {dark}");
        }
    }
    cover.press(cx, "enter");
    assert_eq!(cover.asked(), opens(&light));
}
