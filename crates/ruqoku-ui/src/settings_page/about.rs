//! Settings ▸ General ▸ About and Team: the app, its version and the check
//! for a newer one, where its source and licences are, and who makes it.

use gpui_kit::component::ActiveTheme;
use gpui_kit::{canvas, img};

use ruqoku_core::timestamp::Timestamp;
use ruqoku_core::updates::{self, UpdateError};
use ruqoku_core::web::FetchError;

use super::*;
use crate::updates::UpdateCheck;
use crate::web_view::follow_link;

/// Someone who makes Ruqoku.
struct Member {
    name: &'static str,
    /// The catalogue key of what they do.
    role: &'static str,
    profile: &'static str,
}

const TEAM: &[Member] =
    &[Member { name: "Lyroxide", role: "about.role_author", profile: "https://github.com/Lyroxide" }];

/// How tall the seal stands beside the app's name. It is twice as tall as
/// it is wide.
const SEAL_H: f32 = 72.0;

/// A team member's monogram.
const MONOGRAM: f32 = 40.0;

/// How far under the body's top About stands when it is scrolled to.
const REVEAL_ROOM: f32 = 24.0;

/// Why a check found nothing, in the writer's words.
fn failure(e: UpdateError, lang: Lang) -> String {
    let reason = match e {
        UpdateError::NoRelease => return lang.t("about.status_no_release"),
        UpdateError::Network(FetchError::TimedOut) => lang.t("about.reason_timed_out"),
        UpdateError::Network(FetchError::Status(code)) => {
            lang.t_args("about.reason_status", &[("code", &code.to_string())])
        }
        UpdateError::Network(_) => lang.t("about.reason_unreachable"),
        UpdateError::Malformed => lang.t("about.reason_unreadable"),
    };
    lang.t_args("about.status_failed", &[("reason", &reason)])
}

/// What the last check found, and whether it is news (an update) or a
/// failure, which colour it.
fn status(state: &UpdateCheck, lang: Lang) -> (String, Option<bool>) {
    match state {
        UpdateCheck::Idle => (lang.t("about.status_idle"), None),
        UpdateCheck::Checking => (lang.t("about.status_checking"), None),
        UpdateCheck::Latest { at } => {
            let ago = Timestamp::now().datetime() - at.datetime();
            let text = if ago.whole_seconds() < 60 {
                lang.t("about.status_latest_now")
            } else {
                let local = at.to_local();
                let time = format!("{:02}:{:02}", local.hour(), local.minute());
                lang.t_args("about.status_latest_at", &[("time", &time)])
            };
            (text, None)
        }
        UpdateCheck::Available(r) => {
            (lang.t_args("about.status_available", &[("version", &r.version.to_string())]), Some(true))
        }
        // Finding no release is news, not a fault.
        UpdateCheck::Failed(e) => (failure(*e, lang), (*e != UpdateError::NoRelease).then_some(false)),
    }
}

impl SettingsPage {
    /// A button at a row's end that opens `url` in the browser.
    fn link_button(id: &str, label: String, url: String) -> AnyElement {
        widgets::button(SharedString::from(id.to_string()))
            .debug_selector({
                let id = id.to_string();
                move || id
            })
            .large()
            .outline()
            .icon(gpui_kit::assets::IconName::ExternalLink)
            .label(label)
            .on_click(move |_, _, cx| {
                follow_link(&url, cx);
            })
            .into_any_element()
    }

    /// A line under a row's label.
    fn hint(c: &Chrome, text: String) -> AnyElement {
        div().ui_body().text_color(c.muted).child(text).into_any_element()
    }

    /// The seal, the app's name, what it is for, and its version.
    fn about_header(c: &Chrome, lang: Lang) -> AnyElement {
        div()
            .debug_selector(|| "about-header".into())
            .px_4()
            .py_4()
            .flex()
            .items_center()
            .gap_4()
            .child(img(crate::app::SEAL).flex_none().w(px(SEAL_H / 2.0)).h(px(SEAL_H)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(widgets::strong(div().ui_heading()).child(lang.t("app.name_full")))
                    .child(div().ui_page().text_color(c.muted).child(lang.t("app.tagline")))
                    .child(
                        div()
                            .ui_body()
                            .text_color(c.muted)
                            .child(lang.t_args("about.version", &[("version", env!("CARGO_PKG_VERSION"))])),
                    ),
            )
            .into_any_element()
    }

    fn updates_row(c: &Chrome, cx: &mut Context<Self>) -> AnyElement {
        let lang = cx.lang();
        let state = crate::updates::state(cx);
        let checking = state == UpdateCheck::Checking;
        let (text, tone) = status(&state, lang);
        let hint = div()
            .id("about-update-status")
            .role(Role::Status)
            .aria_label(text.clone())
            .ui_body()
            .text_color(match tone {
                Some(true) => c.accent_text,
                Some(false) => c.warning,
                None => c.muted,
            })
            .child(text)
            .into_any_element();
        let check = widgets::button("about-check")
            .debug_selector(|| "about-check".into())
            .large()
            .outline()
            .icon(gpui_kit::assets::IconName::RefreshCw)
            .label(lang.t(if checking { "about.checking" } else { "about.check" }))
            .disabled(checking)
            .on_click(|_, _, cx| crate::updates::check(cx));
        let download = match &state {
            UpdateCheck::Available(release) => {
                let url = release.url.clone();
                Some(
                    widgets::button("about-download")
                        .debug_selector(|| "about-download".into())
                        .large()
                        .primary()
                        .icon(gpui_kit::assets::IconName::Download)
                        .label(lang.t("about.download"))
                        .on_click(move |_, _, cx| {
                            follow_link(&url, cx);
                        }),
                )
            }
            _ => None,
        };
        let control = div().flex().items_center().gap_2().child(check).children(download);
        Self::row_full("about-updates", lang.t("about.updates"), Some(hint), control, None)
    }

    pub(super) fn about_groups(&mut self, c: &Chrome, cx: &mut Context<Self>) -> Vec<Group> {
        let lang = cx.lang();
        let open = lang.t("about.open");
        let mut fonts: Vec<&str> = ruqoku_text::fonts::BUNDLED.iter().map(|f| f.name).collect();
        if cfg!(target_os = "linux") {
            fonts.push("Noto Color Emoji");
        }
        let mut font_terms = terms_of(&["about.fonts"]);
        font_terms.extend(fonts.iter().map(|f| f.to_string()));
        let source = updates::REPOSITORY.trim_start_matches("https://").to_string();
        let about = vec![
            Entry { terms: terms_of(&["settings.about", "app.tagline"]), element: Self::about_header(c, lang) },
            Entry {
                terms: terms_of(&["about.updates", "about.check"]),
                element: Self::updates_row(c, cx),
            },
            Entry {
                terms: terms_of(&["about.release_notes"]),
                element: Self::row_full(
                    "about-releases",
                    lang.t("about.release_notes"),
                    Some(Self::hint(c, lang.t("about.release_notes_hint"))),
                    Self::link_button("about-releases-open", open.clone(), updates::releases_url()),
                    None,
                ),
            },
            Entry {
                terms: terms_of(&["about.source"]),
                element: Self::row_full(
                    "about-source",
                    lang.t("about.source"),
                    Some(Self::hint(c, source)),
                    Self::link_button("about-source-open", open.clone(), updates::REPOSITORY.to_string()),
                    None,
                ),
            },
            Entry {
                terms: terms_of(&["about.licence"]),
                element: Self::row_full(
                    "about-licence",
                    lang.t("about.licence"),
                    Some(Self::hint(c, lang.t("about.licence_hint"))),
                    div().ui_page().text_color(c.muted).child(env!("CARGO_PKG_LICENSE")),
                    None,
                ),
            },
            Entry {
                terms: font_terms,
                element: Self::row_full(
                    "about-fonts",
                    lang.t("about.fonts"),
                    Some(Self::hint(c, fonts.join(&lang.t("common.list_sep")))),
                    div().ui_page().text_color(c.muted).child(lang.t("about.fonts_licence")),
                    None,
                ),
            },
        ];
        let on_accent = cx.theme().primary_foreground;
        let mut team: Vec<Entry> = TEAM
            .iter()
            .enumerate()
            .map(|(i, m)| {
                let initial = m.name.chars().next().map(|ch| ch.to_uppercase().to_string()).unwrap_or_default();
                let monogram = widgets::strong(
                    div()
                        .size(px(MONOGRAM))
                        .flex_none()
                        .rounded_full()
                        .bg(c.accent)
                        .flex()
                        .items_center()
                        .justify_center()
                        .ui_title()
                        .text_color(on_accent),
                )
                .child(initial);
                let who = div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(monogram)
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().ui_page().child(m.name))
                            .child(div().ui_body().text_color(c.muted).child(lang.t(m.role))),
                    );
                let mut terms = terms_of(&["settings.team", m.role]);
                terms.push(m.name.to_string());
                let id = format!("team-{i}");
                Entry {
                    terms,
                    element: div()
                        .id(SharedString::from(id.clone()))
                        .role(Role::Group)
                        .aria_label(m.name)
                        .min_h(px(Self::ROW_H))
                        .px_4()
                        .py_3()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_6()
                        .child(who)
                        .child(Self::link_button(&format!("{id}-profile"), lang.t("about.profile"), m.profile.into()))
                        .into_any_element(),
                }
            })
            .collect();
        team.push(Entry {
            terms: terms_of(&["about.contributors"]),
            element: Self::row_full(
                "about-contributors",
                lang.t("about.contributors"),
                Some(Self::hint(c, lang.t("about.contributors_hint"))),
                Self::link_button("about-contributors-open", open, updates::contributors_url()),
                None,
            ),
        });
        vec![Group::titled("settings.about", about).marked(self.about_marker()), Group::titled("settings.team", team)]
    }

    /// Over About's title, where it scrolls the body to About when it is
    /// asked to, once it knows where About stands.
    fn about_marker(&self) -> AnyElement {
        let scroll = self.scroll.clone();
        let reveal = self.reveal_about.clone();
        canvas(
            move |bounds, window, _| {
                if reveal.take() {
                    // Where About stands with the body at its top, and room
                    // over it as at the top of the page.
                    let top = bounds.origin.y - scroll.offset().y;
                    let to = scroll.bounds().top() + px(REVEAL_ROOM) - top;
                    scroll.set_offset(point(px(0.0), to.min(px(0.0))));
                    window.request_animation_frame();
                }
            },
            |_, _, _, _| {},
        )
        .w_full()
        .h(px(0.0))
        .into_any_element()
    }

    /// Settings ▸ General, scrolled to About.
    pub fn show_about(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show(Category::General, window, cx);
        self.reveal_about.set(true);
    }
}
