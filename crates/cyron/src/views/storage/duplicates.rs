//! Duplicate finder: files with exactly the same contents. One copy of each
//! always stays.

use std::collections::HashSet;

use cyron_core::analyzer_actions::AnalyzerAction;
use cyron_core::commands;
use cyron_core::duplicates::{DuplicateGroup, DuplicateOptions, DuplicateProgress, DuplicateReport};
use cyron_core::host::HostEvent;
use cyron_core::volumes::VolumeInfo;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Disableable, Icon, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    div, px, AnyElement, AppContext, Context, Entity, IntoElement, ParentElement, Render, SharedString, Styled,
    Subscription, Window,
};

use super::disk_map::working;
use super::{back, name_of, places, remove, skips, Notice};
use crate::format;
use crate::runtime::{self, core};
use crate::storage_model::{self as model, plain};
use crate::theme::{metrics, PaletteExt, Tone};
use crate::ui;

const MB: u64 = 1024 * 1024;
const SIZES: [(u64, &str); 3] = [(MB, "Over 1 MB"), (10 * MB, "Over 10 MB"), (100 * MB, "Over 100 MB")];
/// Sets on screen at once, the most wasteful first.
const SETS: usize = 60;

/// Whether a set is about what someone typed. `words` is lower case.
fn fits(group: &DuplicateGroup, words: &str) -> bool {
    words.is_empty() || group.files.iter().any(|file| plain(&file.path).to_lowercase().contains(words))
}

pub struct DuplicatesView {
    search: Entity<InputState>,
    _search_changed: Subscription,
    drives: Vec<VolumeInfo>,
    min_size: u64,
    job: Option<String>,
    progress: Option<DuplicateProgress>,
    report: Option<DuplicateReport>,
    ticked: HashSet<String>,
    notice: Option<Notice>,
}

impl DuplicatesView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search names and folders"));
        let changed = cx.subscribe_in(&search, window, |view: &mut Self, _, event, _, cx| {
            if matches!(event, InputEvent::Change) {
                // Nothing stays picked once its set is out of sight.
                let words = view.words(cx);
                if let Some(report) = &view.report {
                    for group in report.groups.iter().filter(|group| !fits(group, &words)) {
                        for file in &group.files {
                            view.ticked.remove(&file.path);
                        }
                    }
                }
                cx.notify();
            }
        });
        runtime::run(cx, async { commands::list_volumes() }, |view: &mut Self, drives, _| view.drives = drives);
        Self {
            search,
            _search_changed: changed,
            drives: Vec::new(),
            min_size: MB,
            job: None,
            progress: None,
            report: None,
            ticked: HashSet::new(),
            notice: None,
        }
    }

    fn words(&self, cx: &Context<Self>) -> String {
        self.search.read(cx).value().trim().to_lowercase()
    }

    pub fn scan(&mut self, path: String, cx: &mut Context<Self>) {
        self.stop(cx);
        let job = format!("same-{}", format::now_millis());
        self.job = Some(job.clone());
        self.progress = None;
        self.report = None;
        self.ticked.clear();
        self.notice = None;
        let (include_hidden, exclusions) = skips(cx);
        let options = DuplicateOptions { min_size: self.min_size, include_hidden, exclusions };
        let core = core(cx);
        let id = job.clone();
        runtime::run(
            cx,
            async move { commands::start_duplicate_scan(core.host.clone(), &core.state, id, path, options).await },
            move |view, result, _| {
                if view.job.as_ref() != Some(&job) {
                    return;
                }
                view.job = None;
                match result {
                    Ok(mut report) => {
                        report.groups.sort_by_key(|group| std::cmp::Reverse(group.wasted));
                        if report.cancelled {
                            view.notice = Some((
                                Tone::Caution,
                                "You stopped early".into(),
                                "This shows only what Cyron had found by then.".into(),
                            ));
                        }
                        view.report = Some(report);
                    }
                    Err(reason) => {
                        view.notice = Some((Tone::Danger, "Cyron couldn't look there".into(), reason.into()))
                    }
                }
            },
        );
        cx.notify();
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        if let Some(job) = &self.job {
            commands::cancel_duplicate_scan(&core(cx).state, job.clone());
        }
    }

    pub fn on_host_event(&mut self, event: &HostEvent, cx: &mut Context<Self>) {
        if let Some(progress) = event.payload.downcast_ref::<DuplicateProgress>() {
            if self.job.as_deref() == Some(progress.job_id.as_str()) {
                self.progress = Some(progress.clone());
                cx.notify();
            }
        }
    }

    fn take(&mut self, action: AnalyzerAction, window: &mut Window, cx: &mut Context<Self>) {
        let paths = self.ticked.iter().cloned().collect();
        remove(paths, action, window, cx, |view: &mut Self, notice, gone, cx| {
            view.notice = Some(notice);
            view.ticked.retain(|path| !gone.contains(path));
            if let Some(report) = &mut view.report {
                for group in &mut report.groups {
                    let before = group.files.len();
                    group.files.retain(|file| !gone.contains(&file.path));
                    let freed = group.size * (before - group.files.len()) as u64;
                    report.total_wasted = report.total_wasted.saturating_sub(freed);
                }
                report.groups.retain(|group| group.files.len() > 1);
            }
            cx.notify();
        });
    }

    fn set(&self, group: &DuplicateGroup, cx: &mut Context<Self>) -> AnyElement {
        let p = *cx.palette();
        let name = group.files.first().map(|file| name_of(&file.path).to_string()).unwrap_or_default();
        ui::card(cx)
            .p_4()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .pb_1()
                    .child(ui::truncate(name).text_size(metrics::TEXT_BODY).text_color(p.text_strong))
                    .child(ui::muted(format!("{} copies, {} each", group.files.len(), format::bytes(group.size)), cx).flex_none()),
            )
            .children(group.files.iter().map(|file| {
                let path = file.path.clone();
                let last = model::is_last_copy(group, &path, &self.ticked);
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .py_1()
                    .child(
                        Checkbox::new(SharedString::from(format!("copy-{path}")))
                            .checked(self.ticked.contains(&path))
                            .disabled(last || file.hard_link)
                            .accessibility_label(path.clone())
                            .when(last, |this| this.tooltip("One copy always stays."))
                            .when(file.hard_link, |this| {
                                this.tooltip("The same file under a second name. Removing it frees nothing.")
                            })
                            .on_click(cx.listener({
                                let path = path.clone();
                                move |view, on: &bool, _, cx| {
                                    if *on {
                                        view.ticked.insert(path.clone());
                                    } else {
                                        view.ticked.remove(&path);
                                    }
                                    cx.notify();
                                }
                            })),
                    )
                    .child(ui::truncate(plain(&path).to_string()).flex_1().text_size(px(12.)).text_color(p.text))
                    .children(file.modified.map(|at| ui::muted(format::utc_date(at), cx).flex_none()))
            }))
            .into_any_element()
    }

    fn finished(&self, report: &DuplicateReport, cx: &mut Context<Self>) -> AnyElement {
        if report.groups.is_empty() {
            return ui::card(cx)
                .child(ui::empty_state(
                    IconName::CircleCheck,
                    "No duplicates",
                    "Every file of this size is one of a kind.",
                    None,
                    cx,
                ))
                .into_any_element();
        }
        let chosen: u64 = report
            .groups
            .iter()
            .map(|group| group.size * group.files.iter().filter(|file| self.ticked.contains(&file.path)).count() as u64)
            .sum();
        let words = self.words(cx);
        let found: Vec<_> = report.groups.iter().filter(|group| fits(group, &words)).collect();
        let hidden = found.len().saturating_sub(SETS);
        let sets: Vec<_> = found.into_iter().take(SETS).map(|group| self.set(group, cx)).collect();
        let none = sets.is_empty();
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                ui::card(cx)
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .child(ui::section_title(
                                if self.ticked.is_empty() {
                                    format!("{} in extra copies", format::bytes(report.total_wasted))
                                } else {
                                    format!("{} picked, {}", format::files(self.ticked.len() as u64), format::bytes(chosen))
                                },
                                cx,
                            ))
                            .child(ui::muted("One copy of each file always stays.", cx)),
                    )
                    .child(if self.ticked.is_empty() {
                        Button::new("tick-extras").label("Pick the extra copies").on_click(cx.listener(
                            |view, _, _, cx| {
                                let words = view.words(cx);
                                if let Some(report) = &view.report {
                                    // Only the sets on screen, so nothing is picked unseen.
                                    for group in report.groups.iter().filter(|group| fits(group, &words)).take(SETS) {
                                        model::tick_extras(group, &mut view.ticked);
                                    }
                                }
                                cx.notify();
                            },
                        ))
                    } else {
                        Button::new("tick-none").label("Clear").on_click(cx.listener(|view, _, _, cx| {
                            view.ticked.clear();
                            cx.notify();
                        }))
                    })
                    .child(
                        Button::new("copies-recycle")
                            .label("Move to the Recycle Bin")
                            .primary()
                            .disabled(self.ticked.is_empty())
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.take(AnalyzerAction::Recycle, window, cx)
                            })),
                    ),
            )
            .child(Input::new(&self.search).cleanable(true).prefix(Icon::new(IconName::Search).small()))
            .children(sets)
            .when(none, |this| this.child(ui::muted("No duplicates match.", cx)))
            .when(hidden > 0, |this| {
                this.child(ui::muted(
                    format!("{hidden} smaller sets aren't shown. Clear these first, then look again."),
                    cx,
                ))
            })
            .into_any_element()
    }
}

impl Render for DuplicatesView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let again = self.report.is_some().then(|| {
            Button::new("copies-again")
                .label("Look somewhere else")
                .on_click(cx.listener(|view, _, _, cx| {
                    view.report = None;
                    view.notice = None;
                    view.ticked.clear();
                    cx.notify();
                }))
                .into_any_element()
        });
        let body = if self.job.is_some() {
            let detail = self.progress.as_ref().map_or_else(
                || "Starting…".to_string(),
                |now| format!("{} looked at. {}", format::files(now.files), plain(&now.current_path)),
            );
            working("Comparing files", detail, Self::stop, cx)
        } else if let Some(report) = self.report.take() {
            let body = self.finished(&report, cx);
            self.report = Some(report);
            body
        } else {
            let labels: Vec<SharedString> = SIZES.iter().map(|(_, label)| (*label).into()).collect();
            let picked = SIZES.iter().position(|(size, _)| *size == self.min_size).unwrap_or(0);
            let view = cx.entity();
            div()
                .flex()
                .flex_col()
                .gap_4()
                .child(div().flex().child(ui::segmented(
                    "copies-size",
                    &labels,
                    picked,
                    move |index, _, cx| {
                        view.update(cx, |view, cx| {
                            view.min_size = SIZES[index].0;
                            cx.notify();
                        })
                    },
                    cx,
                )))
                .child(places(&self.drives, Self::scan, cx))
                .into_any_element()
        };
        ui::page(
            "duplicates-scroll",
            div()
                .child(back())
                .child(ui::page_header("Duplicate files", "Find files you have more than once.", again, cx))
                .when_some(self.notice.clone(), |this, (tone, title, body)| {
                    this.child(ui::banner(tone, title, body, cx))
                })
                .child(body),
        )
    }
}
