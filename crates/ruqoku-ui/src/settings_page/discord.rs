use gpui_kit::img;

use super::*;
use crate::discord::{Status, activity};

impl SettingsPage {
    pub(super) fn discord_group(&self, c: &Chrome, settings: &AppSettings, cx: &mut Context<Self>) -> Group {
        let share = settings.discord_presence;
        let label = cx.t("discord.share");
        let control = Self::toggle("discord-share", &label, share, cx, |page, on, cx| {
            page.set(cx, |s| s.discord_presence = on);
        });
        let mut entries = vec![
            Entry {
                terms: terms_of(&["discord.share", "discord.share_hint"]),
                element: Self::row_with_hint(
                    c,
                    "discord-share",
                    label,
                    Some((cx.t("discord.share_hint"), false)),
                    control,
                    share,
                    cx,
                    |page, _, cx| page.set(cx, |s| s.discord_presence = false),
                ),
            },
            Self::toggle_row(
                c,
                "discord.show_title",
                "discord-title",
                settings.discord_project_title,
                false,
                cx,
                |s, on| s.discord_project_title = on,
            ),
        ];
        if let Some(project) = self.project.as_ref().and_then(WeakEntity::upgrade) {
            if let Some(preview) = project.update(cx, |p, cx| activity(p, cx)) {
                let (status, tone) = match (share, cx.try_global::<Status>()) {
                    (false, _) => ("settings.preview", c.muted),
                    (true, Some(Status::Shared)) => ("discord.shared", c.accent_text),
                    (true, Some(Status::Rejected)) => ("discord.rejected", c.warning),
                    _ => ("discord.waiting", c.muted),
                };
                let label = cx.t(status);
                let row = Self::line()
                    .debug_selector(|| "discord-preview".into())
                    .py_3()
                    .child(
                        img(crate::app::APP_ICON)
                            .id("discord-logo")
                            .flex_none()
                            .size(px(52.0))
                            .tooltip(move |w, cx| widgets::tooltip(preview.tooltip.clone(), cx).build(w, cx)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(widgets::strong(div().ui_page().truncate()).child(preview.details))
                            .child(div().ui_body().text_color(c.muted).child(preview.state)),
                    )
                    .child(
                        div()
                            .id("discord-status")
                            .role(Role::Status)
                            .aria_label(label.clone())
                            .flex_none()
                            .ui_body()
                            .text_color(tone)
                            .child(label),
                    );
                entries.push(Entry {
                    terms: terms_of(&["discord.share", "discord.show_title", "settings.preview"]),
                    element: row.into_any_element(),
                });
            }
        } else if share {
            entries.push(Entry {
                terms: terms_of(&["discord.share"]),
                element: Self::note(c, cx.t("discord.no_project")),
            });
        }
        Group::titled("settings.discord", entries)
    }
}
