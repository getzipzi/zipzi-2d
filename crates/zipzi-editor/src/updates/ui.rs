//! Quiet window chrome; progress, release notes and failures live in this panel.
use super::{Phase, Updater};
use crate::{t, ui::compact};
use gpui_kit::base::Link;
use gpui_kit::component::{
    ActiveTheme, Disableable, Sizable, WindowExt,
    button::{Button, ButtonVariants},
    checkbox::Checkbox,
    text::{TextView, TextViewStyle},
};
use gpui_kit::{prelude::*, *};

pub(crate) fn show(window: &mut Window, cx: &mut App, check: bool) {
    let updater = super::init(cx);
    if check {
        updater.update(cx, |updater, cx| updater.check(cx));
    }
    let panel = cx.new(|cx| {
        let subscription = cx.observe(&updater, |_, _, cx| cx.notify());
        UpdatePanel {
            updater,
            _subscription: subscription,
        }
    });
    window.open_dialog(cx, move |dialog, _, _| {
        dialog
            .title(t!("updates.title"))
            .width(px(480.))
            .child(panel.clone())
    });
}

struct UpdatePanel {
    updater: Entity<Updater>,
    _subscription: Subscription,
}

impl Render for UpdatePanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let updater = self.updater.read(cx);
        let phase = updater.phase.clone();
        let automatic = updater.automatic;
        let detail = updater.detail.clone();
        let candidate = updater
            .release
            .as_ref()
            .filter(|_| phase != Phase::Checking)
            .map(|release| &release.TargetFullRelease);
        let installed = env!("CARGO_PKG_VERSION");
        let version = match candidate {
            Some(release) => t!(
                "updates.version_transition",
                current = installed,
                target = release.Version.as_str()
            ),
            None => t!("updates.installed", version = installed),
        }
        .into_owned();
        let release_url =
            candidate.map(|release| format!("{}/tag/v{}", super::DOWNLOADS, release.Version));
        let notes = candidate
            .map(|release| release.NotesMarkdown.trim())
            .filter(|notes| !notes.is_empty())
            .map(|notes| notes.chars().take(4096).collect::<String>());
        let status = match phase {
            Phase::Unavailable => t!("updates.unavailable"),
            Phase::Idle => t!("updates.idle"),
            Phase::Checking => t!("updates.checking"),
            Phase::Current => t!("updates.current"),
            Phase::Available => t!("updates.available"),
            Phase::Downloading(progress) => t!("updates.downloading", progress = progress),
            Phase::Ready => t!("updates.ready"),
            Phase::Applying => t!("updates.applying"),
            Phase::Failed => t!("updates.failed"),
        }
        .into_owned();
        let (label, enabled) = match phase {
            Phase::Available => (t!("updates.download"), true),
            Phase::Ready => (t!("updates.restart"), true),
            Phase::Unavailable => (t!("updates.download_page"), true),
            _ => (t!("updates.check"), !phase.busy()),
        };
        let action_updater = self.updater.clone();
        let preference_updater = self.updater.clone();
        div()
            .id("updates-panel")
            .test_support()
            .flex()
            .flex_col()
            .gap_3()
            .text_size(compact::rem(compact::BODY))
            .child(div().text_color(cx.theme().muted_foreground).child(version))
            .child(div().id("updates-status").test_support().child(status))
            .when_some(detail, |panel, detail| {
                panel.child(
                    div()
                        .id("updates-detail")
                        .test_support()
                        .text_color(cx.theme().muted_foreground)
                        .child(detail.chars().take(2048).collect::<String>()),
                )
            })
            .when_some(notes, |panel, notes| {
                panel.child(
                    div()
                        .id("updates-release-notes")
                        .test_support()
                        .max_h(px(200.))
                        .overflow_y_scroll()
                        .child(
                            TextView::markdown("updates-notes-content", notes)
                                .style(TextViewStyle::default().paragraph_gap(rems(0.45)))
                                .on_link_click(|url, _, _, cx| {
                                    if url.starts_with("https://") {
                                        cx.open_url(url);
                                    }
                                }),
                        ),
                )
            })
            .child(
                Checkbox::new("updates-automatic")
                    .small()
                    .text_size(compact::rem(compact::BODY))
                    .label(t!("updates.automatic").into_owned())
                    .checked(automatic)
                    .disabled(phase == Phase::Unavailable || phase == Phase::Applying)
                    .on_click(move |value, _, cx| {
                        preference_updater
                            .update(cx, |updater, cx| updater.set_automatic(*value, cx));
                    }),
            )
            .child(
                div()
                    .text_size(compact::rem(compact::CAPTION))
                    .text_color(cx.theme().muted_foreground)
                    .child(t!("updates.safe_exit")),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .justify_end()
                    .when_some(release_url, |footer, release_url| {
                        footer.justify_between().child(
                            div().id("updates-release-page").test_support().child(
                                Link::new("updates-release-link")
                                    .href(release_url)
                                    .open_with(|href, _, _, cx| cx.open_url(href))
                                    .text_color(cx.theme().link)
                                    .underline()
                                    .child(t!("updates.full_release_notes")),
                            ),
                        )
                    })
                    .child(
                        Button::new("updates-primary")
                            .small()
                            .primary()
                            .label(label.into_owned())
                            .disabled(!enabled)
                            .on_click(move |_, window, cx| {
                                let phase = action_updater.read(cx).phase.clone();
                                match phase {
                                    Phase::Unavailable => cx.open_url(super::DOWNLOADS),
                                    Phase::Ready => super::restart(window, cx),
                                    Phase::Available => action_updater
                                        .update(cx, |updater, cx| updater.download(cx)),
                                    _ => action_updater.update(cx, |updater, cx| updater.check(cx)),
                                }
                            }),
                    ),
            )
    }
}
