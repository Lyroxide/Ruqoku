use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::Arc;

use gpui_kit::component::input::{InputState, Textarea, TextareaState};
use gpui_kit::component::{Disableable, IconName};
use gpui_kit::{
    App, AppContext, Context, Div, Entity, InteractiveElement, IntoElement, ParentElement, PathPromptOptions, Styled,
    Subscription, Task, Window, div, px,
};
use ruqoku_core::i18n::format_int;
use ruqoku_editor::Translate;
use ruqoku_proofread::{Settings, SettingsError, validate_pack};

use super::{Panel, Row};
use crate::scale::TypeScale;
use crate::theme::Chrome;
use crate::widgets::{self, IconButton, Named};

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
enum List {
    Ignored,
    Phrases,
    Names,
    Groups,
}

impl List {
    fn label(self) -> &'static str {
        match self {
            Self::Ignored => "proofread.ignored_words",
            Self::Phrases => "proofread.tracked_phrases",
            Self::Names => "proofread.protected_names",
            Self::Groups => "proofread.spelling_groups",
        }
    }

    fn editor(self, text: String, window: &mut Window, cx: &mut Context<Panel>) -> ListEditor {
        let input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(3, 8).default_value(text));
        let key = if self == Self::Groups { "proofread.group_example" } else { "proofread.list_hint" };
        let placeholder = widgets::placeholder(&input, key, window, cx);
        ListEditor { input, _placeholder: placeholder }
    }
}

struct ListEditor {
    input: Entity<TextareaState>,
    _placeholder: Subscription,
}

#[derive(Clone, Default)]
pub(super) struct ReviewSettings {
    pub(super) scan: Settings,
    pub(super) ignored: Vec<String>,
}

impl ReviewSettings {
    pub(super) fn into_saved(self) -> Settings {
        Settings { ignore: self.ignored, ..self.scan }
    }

    fn set_list(&mut self, list: List, text: &str) {
        let entries = lines(text);
        match list {
            List::Ignored => self.ignored = entries.map(str::to_owned).collect(),
            List::Phrases => self.scan.phrases = entries.map(str::to_owned).collect(),
            List::Names => self.scan.names = entries.map(str::to_owned).collect(),
            List::Groups => {
                self.scan.groups =
                    entries.map(|line| line.split(['/', '／']).map(|s| s.trim().to_owned()).collect()).collect();
            }
        }
    }
}

pub(super) struct Options {
    window: Entity<InputState>,
    repeats: Entity<InputState>,
    endings: Entity<InputState>,
    infer_continuations: bool,
    extra_quotes: bool,
    selected: List,
    editors: HashMap<List, ListEditor>,
    pack: PackState,
}

impl Options {
    pub(super) fn new(defaults: &Settings, window: &mut Window, cx: &mut Context<Panel>) -> Self {
        let selected = List::Ignored;
        let lists = [
            (List::Ignored, defaults.ignore.join("\n")),
            (List::Phrases, defaults.phrases.join("\n")),
            (List::Names, defaults.names.join("\n")),
            (List::Groups, defaults.groups.iter().map(|group| group.join(" / ")).collect::<Vec<_>>().join("\n")),
        ];
        let editors = lists
            .into_iter()
            .filter(|(list, text)| *list == selected || !text.is_empty())
            .map(|(list, text)| (list, list.editor(text, window, cx)))
            .collect();
        Self {
            window: cx.new(|cx| InputState::new(window, cx).default_value(defaults.window.to_string())),
            repeats: cx.new(|cx| InputState::new(window, cx).default_value(defaults.min_repeats.to_string())),
            endings: cx.new(|cx| InputState::new(window, cx).default_value(defaults.ending_run.to_string())),
            infer_continuations: defaults.infer_continuations,
            extra_quotes: defaults.extra_quotes,
            selected,
            editors,
            pack: PackState::Empty,
        }
    }

    pub(super) fn settings(&self, cx: &App) -> Result<ReviewSettings, &'static str> {
        let number = |field: &Entity<InputState>| {
            widgets::parse_count(&field.read(cx).value()).ok_or("proofread.invalid_numbers")
        };
        let scan = Settings {
            window: number(&self.window)?.try_into().map_err(|_| "proofread.invalid_numbers")?,
            min_repeats: number(&self.repeats)?,
            ending_run: number(&self.endings)?,
            infer_continuations: self.infer_continuations,
            extra_quotes: self.extra_quotes,
            ..Settings::default()
        };
        let mut settings = ReviewSettings { scan, ignored: Vec::new() };
        for (list, editor) in &self.editors {
            settings.set_list(*list, &editor.input.read(cx).value());
        }
        settings.scan.validate().map_err(|e| match e {
            SettingsError::Threshold => "proofread.invalid_numbers",
            SettingsError::SpellingGroup => "proofread.invalid_groups",
        })?;
        Ok(settings)
    }

    pub(super) fn toggle_ignore(&self, row: &Row, window: &mut Window, cx: &mut Context<Panel>) {
        let ignored = &self.editors[&List::Ignored].input;
        let text = ignored.read(cx).value();
        let next = if row.ignored_by.is_empty() {
            let separator = if text.is_empty() || text.ends_with('\n') { "" } else { "\n" };
            format!("{text}{separator}{}", row.label)
        } else {
            text.lines().filter(|line| !row.ignored_by.contains(line.trim())).collect::<Vec<_>>().join("\n")
        };
        ignored.update(cx, |input, cx| input.replace_all(next, window, cx));
    }

    pub(super) fn ignored(&self, cx: &App) -> Vec<String> {
        lines(&self.editors[&List::Ignored].input.read(cx).value()).map(str::to_owned).collect()
    }

    pub(super) fn pack(&self) -> Option<Arc<str>> {
        let PackState::Ready(pack) = &self.pack else { return None };
        Some(pack.text.clone())
    }

    pub(super) fn loading(&self) -> bool {
        matches!(self.pack, PackState::Loading { .. })
    }
}

fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines().map(str::trim).filter(|s| !s.is_empty())
}

enum PackState {
    Empty,
    Loading { _task: Task<()> },
    Ready(Pack),
    Failed(&'static str),
}

struct Pack {
    name: String,
    text: Arc<str>,
    groups: usize,
}

const MAX_PACK_BYTES: u64 = 32 * 1024 * 1024;

fn read_pack(path: &Path) -> Result<Pack, &'static str> {
    let meta = path.metadata().map_err(|_| "proofread.pack_unreadable")?;
    if !meta.is_file() {
        return Err("proofread.pack_unreadable");
    }
    if meta.len() > MAX_PACK_BYTES {
        return Err("proofread.pack_too_large");
    }
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(MAX_PACK_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|_| "proofread.pack_unreadable")?;
    if bytes.len() as u64 > MAX_PACK_BYTES {
        return Err("proofread.pack_too_large");
    }
    let text = String::from_utf8(bytes).map_err(|_| "proofread.pack_invalid")?;
    let groups = validate_pack(&text).map_err(|_| "proofread.pack_invalid")?;
    let name = path.file_name().ok_or("proofread.pack_unreadable")?.to_string_lossy().into_owned();
    Ok(Pack { name, text: text.into(), groups })
}

impl Panel {
    fn choose_pack(&mut self, cx: &mut Context<Self>) {
        if self.options.loading() {
            return;
        }
        let prompt = Some(cx.t("proofread.add_pack").into());
        let rx = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt });
        let task = cx.spawn(async move |panel, cx| {
            let pack = match rx.await {
                Ok(Ok(Some(paths))) => match paths.into_iter().next() {
                    Some(path) => cx
                        .background_spawn(async move { read_pack(&path) })
                        .await
                        .map_or_else(PackState::Failed, PackState::Ready),
                    None => PackState::Empty,
                },
                Ok(Ok(None)) => PackState::Empty,
                _ => PackState::Failed("proofread.pack_unreadable"),
            };
            let _ = panel.update(cx, |panel: &mut Self, cx| {
                panel.options.pack = pack;
                cx.notify();
            });
        });
        self.options.pack = PackState::Loading { _task: task };
        cx.notify();
    }

    fn pack_control(&self, c: &Chrome, cx: &Context<Self>) -> Div {
        if let PackState::Ready(pack) = &self.options.pack {
            let count = cx.t_args("proofread.pack_count", &[("n", &format_int(pack.groups))]);
            return div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().truncate().child(pack.name.clone()))
                        .child(div().ui_small().text_color(c.muted).child(count)),
                )
                .child(
                    widgets::mini_icon("proofread-remove-pack")
                        .debug_selector(|| "proofread-remove-pack".into())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.focus.focus(window, cx);
                            this.options.pack = PackState::Empty;
                            cx.notify();
                        }))
                        .icon_tip(IconName::Close, cx.t("proofread.remove_pack")),
                );
        }
        let loading = self.options.loading();
        let label = cx.t(if loading { "proofread.loading_pack" } else { "proofread.add_pack" });
        let mut row = div().flex().flex_col().gap_1().child(
            widgets::button("proofread-add-pack")
                .debug_selector(|| "proofread-add-pack".into())
                .outline()
                .w_full()
                .named(label)
                .disabled(loading)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.focus.focus(window, cx);
                    this.choose_pack(cx);
                })),
        );
        if let PackState::Failed(key) = self.options.pack {
            row = row.child(
                widgets::readout("proofread-pack-problem", cx.t(key), true)
                    .debug_selector(|| "proofread-pack-problem".into())
                    .ui_small()
                    .text_color(c.danger),
            );
        }
        row
    }

    pub(super) fn render_options(&self, c: &Chrome, cx: &mut Context<Self>) -> Div {
        let o = &self.options;
        let number = |key: &'static str, input: &Entity<InputState>| {
            let label = cx.t(key);
            let control = div()
                .debug_selector(move || key.replace('.', "-"))
                .w(px(68.))
                .on_action(widgets::keep_enter_in_field)
                .child(widgets::input(input).aria_label(label.clone()));
            row(label, control)
        };
        let infer = cx.t("proofread.infer_continuations");
        let extra = cx.t("proofread.extra_quotes");
        let lists = [List::Ignored, List::Phrases, List::Names, List::Groups];
        let choice = widgets::menu_choice(
            "proofread-list",
            lists.into_iter().map(|list| (list, cx.t(list.label()))).collect(),
            o.selected,
            cx,
            |panel, list, window, cx| {
                let o = &mut panel.options;
                o.editors.entry(list).or_insert_with(|| list.editor(String::new(), window, cx));
                o.selected = list;
                cx.notify();
            },
        );
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap_2()
            .ui_body()
            .child(number("proofread.window", &o.window))
            .child(number("proofread.min_repeats", &o.repeats))
            .child(number("proofread.ending_run", &o.endings))
            .child(row(
                infer.clone(),
                widgets::switch("proofread-infer", infer, o.infer_continuations).on_click(cx.listener(
                    |this, on: &bool, _, cx| {
                        this.options.infer_continuations = *on;
                        cx.notify();
                    },
                )),
            ))
            .child(row(
                extra.clone(),
                widgets::switch("proofread-extra", extra, o.extra_quotes).on_click(cx.listener(
                    |this, on: &bool, _, cx| {
                        this.options.extra_quotes = *on;
                        cx.notify();
                    },
                )),
            ))
            .child(choice)
            .child(Textarea::new(&o.editors[&o.selected].input).aria_label(cx.t(o.selected.label())).ui_body())
            .child(self.pack_control(c, cx))
    }
}

fn row(name: String, control: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_1()
        .child(div().flex_1().min_w(px(90.)).child(name))
        .child(div().flex_none().child(control))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_preserve_internal_spaces_and_split_only_spellings() {
        let mut settings = ReviewSettings::default();
        settings.set_list(List::Ignored, " そして \n　\n 彼\r\n");
        settings.set_list(List::Phrases, " 時計 / 針 \n");
        settings.set_list(List::Names, " 山田 太郎 \n");
        settings.set_list(List::Groups, "時計 / とけい\n\n針／はり");
        assert!(settings.scan.ignore.is_empty());
        assert_eq!(settings.clone().into_saved().ignore, ["そして", "彼"]);
        assert_eq!(settings.scan.phrases, ["時計 / 針"]);
        assert_eq!(settings.scan.names, ["山田 太郎"]);
        assert_eq!(settings.scan.groups, [["時計", "とけい"], ["針", "はり"]]);
        settings.scan.validate().unwrap();
        for invalid in ["時計 / / とけい", "時計", "時計/とけい\nとけい/トケイ"] {
            settings.set_list(List::Groups, invalid);
            assert!(settings.scan.validate().is_err());
        }
    }

    #[test]
    fn only_valid_utf8_packs_within_the_size_limit_are_accepted() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read_pack(dir.path()).err(), Some("proofread.pack_unreadable"));
        let file = dir.path().join("words.tsv");
        let text = "時計\tとけい\n針\tはり\n";
        std::fs::write(&file, text).unwrap();
        let pack = read_pack(&file).unwrap();
        assert_eq!(pack.name, "words.tsv");
        assert_eq!(&*pack.text, text);
        assert_eq!(pack.groups, 2);
        std::fs::write(&file, "時計\n").unwrap();
        assert_eq!(read_pack(&file).err(), Some("proofread.pack_invalid"));
        std::fs::write(&file, [0xff]).unwrap();
        assert_eq!(read_pack(&file).err(), Some("proofread.pack_invalid"));
        File::create(&file).unwrap().set_len(MAX_PACK_BYTES + 1).unwrap();
        assert_eq!(read_pack(&file).err(), Some("proofread.pack_too_large"));
    }
}
