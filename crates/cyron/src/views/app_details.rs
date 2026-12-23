//! One program's details: what it is, how much space it really takes, and
//! how to remove it.

use cyron_core::app_logo::LogoSource;
use cyron_core::apps::InstalledApp;
use cyron_core::commands;
use cyron_core::scan::Measured;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Placement, Sizable, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    div, px, AnyElement, App, AppContext, Context, Entity, FontWeight, InteractiveElement,
    IntoElement, ParentElement, Render, StatefulInteractiveElement, Styled, Window,
};

use crate::components::app_logo;
use crate::apps_model::{AppFacts, Removal, Source};
use crate::runtime;
use crate::theme::{metrics, PaletteExt};
use crate::views::apps::{facts, AppsView};
use crate::{components, format, ui};

enum Size {
    Unknown,
    Measuring,
    Measured(Measured),
    Failed(String),
}

pub struct AppDetails {
    app: InstalledApp,
    facts: AppFacts,
    page: Entity<AppsView>,
    size: Size,
    details_open: bool,
    open_error: Option<String>,
}

impl AppDetails {
    pub fn open(app: InstalledApp, page: Entity<AppsView>, window: &mut Window, cx: &mut App) {
        let view = cx.new(|cx| {
            let mut view = Self {
                facts: facts(&app),
                app,
                page,
                size: Size::Unknown,
                details_open: false,
                open_error: None,
            };
            view.measure(cx);
            view
        });
        window.open_sheet_at(Placement::Right, cx, move |base, _, _| {
            base.size(px(480.)).pb_4().resizable(false).child(view.clone())
        });
    }

    /// Installers often report no size or a wrong one, so the folder itself
    /// is measured. This only reads.
    fn measure(&mut self, cx: &mut Context<Self>) {
        let Some(folder) = self.app.install_location.clone().filter(|path| !path.trim().is_empty())
        else {
            return;
        };
        if self.facts.removal == Removal::ListingOnly {
            return;
        }
        self.size = Size::Measuring;
        runtime::run(cx, commands::measure_path(folder), |view, result, _| {
            view.size = match result {
                Ok(measured) => Size::Measured(measured),
                Err(reason) => Size::Failed(reason),
            };
        });
    }

    fn size_text(&self) -> String {
        match (&self.size, self.facts.size) {
            (Size::Measured(measured), _) => format!(
                "{} in {}",
                format::bytes(measured.size),
                format::files(measured.file_count)
            ),
            (Size::Measuring, Some(size)) => format!("About {}. Measuring…", format::bytes(size)),
            (Size::Measuring, None) => "Measuring…".into(),
            (_, Some(size)) => format!("About {}", format::bytes(size)),
            _ => "Not known".into(),
        }
    }

    fn remove(&self, removal: Removal, window: &mut Window, cx: &mut Context<Self>) {
        let app = self.app.clone();
        let page = self.page.clone();
        // The uninstall sheet replaces this one, so let this click finish
        // before swapping them.
        window.defer(cx, move |window, cx| {
            page.update(cx, |page, cx| page.uninstall(app, removal, window, cx));
        });
    }
}

impl Render for AppDetails {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = *cx.palette();
        let entity = cx.entity();
        let facts = &self.facts;
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut row = |key: &'static str, value: String| {
            rows.push(ui::key_value(key, value, cx).into_any_element());
        };
        if let Some(publisher) = &facts.publisher {
            row("Made by", publisher.clone());
        }
        if let Some(version) = &facts.version {
            row("Version", version.clone());
        }
        row("Size", self.size_text());
        if let Some(date) = format::install_date(self.app.install_date.as_deref()) {
            row("Installed", date);
        }
        row(
            "For",
            if facts.everyone { "Everyone on this PC" } else { "Only your account" }.into(),
        );
        if facts.source != Source::Program {
            row("Kind", facts.source.label().into());
        }

        let technical = || {
            let mut list = div().flex().flex_col();
            let lines = [
                ("Folder", self.app.install_location.clone()),
                ("Uninstaller", self.app.uninstall_string.clone()),
                ("Found in", Some(self.app.hive.clone())),
                ("How", self.app.detection_reason.clone()),
                (
                    "Size",
                    match &self.size {
                        Size::Failed(reason) => Some(reason.clone()),
                        _ => None,
                    },
                ),
            ];
            for (key, value) in lines {
                if let Some(value) = value {
                    list = list.child(ui::key_value(key, ui::mono(value, cx), cx));
                }
            }
            list.into_any_element()
        };
        let removal = facts.removal;
        let folder = self.app.install_location.clone().filter(|_| removal != Removal::ListingOnly);

        div()
            .size_full()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(app_logo(LogoSource::app(&self.app), &facts.name, metrics::TILE, cx))
                    .child(
                        div()
                            .min_w_0()
                            .text_size(px(20.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text_strong)
                            .child(facts.name.clone()),
                    ),
            )
            .child(
                div()
                    .id("details-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .when(removal == Removal::ListingOnly, |this| {
                        this.child(ui::muted(
                            "This app is already gone. Only its old entry in Windows' list is left.",
                            cx,
                        ))
                    })
                    .child(div().flex().flex_col().children(rows))
                    .when_some(folder, |this, folder| {
                        this.child(
                            div().flex().child(
                                Button::new("details-folder")
                                    .label("Open its folder")
                                    .small()
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        view.open_error =
                                            commands::reveal_path(folder.clone()).err();
                                        cx.notify();
                                    })),
                            ),
                        )
                    })
                    .when_some(self.open_error.clone(), |this, error| {
                        this.child(ui::inline_error(error, cx))
                    })
                    .child(components::details_disclosure(
                        "details-more",
                        self.details_open,
                        move |_, cx| {
                            entity.update(cx, |view, cx| {
                                view.details_open = !view.details_open;
                                cx.notify();
                            })
                        },
                        technical,
                        cx,
                    )),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("details-close")
                            .label("Close")
                            .on_click(|_, window, cx| window.close_sheet(cx)),
                    )
                    .when(removal.allowed(), |this| {
                        this.child(
                            Button::new("details-remove")
                                .label(removal.button())
                                .primary()
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    view.remove(removal, window, cx)
                                })),
                        )
                    }),
            )
    }
}
