//! Leftovers: what removed apps left behind, and what Windows blocked.
//!
//! The top card lists what an earlier cleanup couldn't finish, with the one
//! step that helps. Below it are removed apps that still have something here,
//! storage from tools that are gone, and entries that point at nothing. Every
//! button opens the shared Review sheet on a fresh check; the backend then
//! asks Windows for permission itself when something needs it.

use cyron_core::caches::CacheTarget;
use cyron_core::commands;
use cyron_core::health::DeadEntryScanReport;
use cyron_core::leftover_cleanup::{CleanupOutcome, CleanupStep, PROGRESS_EVENT};
use cyron_core::leftover_waiting::WaitingLeftovers;
use cyron_core::leftovers::LeftoverScanReport;
use cyron_core::host::HostEvent;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Disableable, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    div, px, AnyElement, App, AppContext, Context, Entity, FontWeight, IntoElement, ParentElement, Render, SharedString, StatefulInteractiveElement, Styled,
    Subscription, Window,
};

use crate::free_space_model::{self, RunFacts, RunTone};
use crate::leftovers_model as model;
use crate::review_sheet::{ReviewItem, ReviewSheet};
use crate::runtime::{self, core};
use crate::safety::SafetyLevel;
use crate::theme::{metrics, PaletteExt, Tone};
use crate::{components, format, plain_copy, ui};

#[derive(Default)]
struct Found {
    waiting: Vec<WaitingLeftovers>,
    apps: Vec<LeftoverScanReport>,
    storage: Vec<CacheTarget>,
    broken: Vec<ReviewItem>,
    /// Parts of the check that didn't work.
    problems: Vec<String>,
}

/// What the Review sheet's confirm button runs.
#[derive(Clone)]
enum Removal {
    App { app_id: String, plan_id: String },
    Waiting { app_id: String, close_running: bool },
    Storage { plan_id: String },
    Broken,
}

struct Review {
    removal: Removal,
    items: Vec<ReviewItem>,
    /// Said above the list: what will be closed, that Windows will ask.
    note: Option<String>,
    /// Tick everything, not only what is safe by default.
    all: bool,
}

struct Notice {
    tone: Tone,
    title: String,
    body: String,
}

pub struct LeftoversView {
    generation: u64,
    checking: bool,
    found: Option<Found>,
    /// The words beside the spinner while something runs.
    busy: Option<SharedString>,
    notice: Option<Notice>,
    pending_review: Option<Review>,
    details_open: bool,
    name: Entity<InputState>,
    _name_events: Subscription,
}

impl LeftoversView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("Name of an app you removed"));
        let events = cx.subscribe_in(&name, window, |view, _, event, _, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                view.look_for_name(cx);
            }
        });
        let mut view = Self {
            generation: 0,
            checking: false,
            found: None,
            busy: None,
            notice: None,
            pending_review: None,
            details_open: false,
            name,
            _name_events: events,
        };
        view.check(cx);
        view
    }

    /* -------------------------------------------------------------- check */

    pub fn check(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        let generation = self.generation;
        self.checking = true;
        let host = core(cx).host.clone();
        runtime::run(
            cx,
            async move {
                let (waiting, apps, storage, dead) = futures_util::join!(
                    commands::list_waiting_leftovers(host.clone()),
                    commands::scan_removed_programs(host.clone()),
                    commands::list_caches(None),
                    commands::scan_dead_entries(),
                );
                let mut found = Found::default();
                let mut problem = |what: &str, why: String| found.problems.push(format!("{what}: {why}"));
                let waiting = waiting.unwrap_or_else(|why| { problem("Waiting", why); Vec::new() });
                let mut apps = apps.unwrap_or_else(|why| { problem("Removed apps", why); Vec::new() });
                let storage = storage.map(|list| list.targets).unwrap_or_else(|why| { problem("Storage", why); Vec::new() });
                let broken = dead.map(broken_items).unwrap_or_else(|why| { problem("Broken entries", why); Vec::new() });
                // What already waits above isn't listed a second time.
                for app in &mut apps {
                    let listed: Vec<&str> = waiting
                        .iter()
                        .filter(|one| one.program.app_id == app.app_id)
                        .flat_map(|one| one.items.iter().map(|item| item.item.path.as_str()))
                        .collect();
                    app.candidates.retain(|one| !listed.contains(&one.path.as_str()));
                }
                apps.retain(|app| !app.candidates.is_empty());
                found.waiting = waiting;
                found.apps = apps;
                found.storage = storage
                    .into_iter()
                    .filter(|one| {
                        one.exists
                            && one.size > 0
                            && one.install_state == "not-detected"
                            && SafetyLevel::from_risk(&one.risk).selectable()
                    })
                    .collect();
                found.broken = broken;
                found
            },
            move |view, found, _| {
                if view.generation == generation {
                    view.checking = false;
                    view.found = Some(found);
                }
            },
        );
        cx.notify();
    }

    /// Runs `work` with `busy` on screen, then opens the Review sheet on what
    /// it found, or says why not.
    fn prepare(
        &mut self,
        busy: String,
        work: impl std::future::Future<Output = Result<Option<Review>, String>> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some(busy.into());
        self.notice = None;
        runtime::run(cx, work, |view, result, _| {
            view.busy = None;
            match result {
                Ok(Some(review)) => view.pending_review = Some(review),
                Ok(None) => {
                    view.notice = Some(Notice {
                        tone: Tone::Safe,
                        title: "Nothing left behind".into(),
                        body: "Cyron found no files or settings for it.".into(),
                    })
                }
                Err(why) => {
                    view.notice = Some(Notice {
                        tone: Tone::Danger,
                        title: "Cyron couldn't check that".into(),
                        body: why,
                    })
                }
            }
        });
        cx.notify();
    }

    fn review_app(&mut self, app_id: String, name: &str, cx: &mut Context<Self>) {
        let core = core(cx);
        self.prepare(
            format!("Checking what {name} left behind…"),
            async move {
                commands::scan_app_leftovers(core.host.clone(), &core.state, app_id).await.map(app_review)
            },
            cx,
        );
    }

    /// For apps removed before Cyron was here to notice.
    fn look_for_name(&mut self, cx: &mut Context<Self>) {
        let name = self.name.read(cx).value().trim().to_string();
        if name.is_empty() {
            return;
        }
        let core = core(cx);
        self.prepare(
            format!("Looking for {name}…"),
            async move { commands::scan_named_remnants(&core.state, name, None, None).await.map(app_review) },
            cx,
        );
    }

    fn review_storage(&mut self, cx: &mut Context<Self>) {
        let Some(found) = &self.found else { return };
        let ids: Vec<String> = found.storage.iter().map(|one| one.id.clone()).collect();
        let core = core(cx);
        self.prepare(
            "Measuring…".into(),
            async move {
                let preview = commands::preview_cleanup(&core.state, ids, None).await?;
                let items = preview
                    .targets
                    .iter()
                    .filter(|one| one.includable)
                    .map(|one| ReviewItem {
                        id: one.id.clone(),
                        title: plain_copy::for_cache(&one.id)
                            .map_or_else(|| one.label.clone().into(), |words| words.title.into()),
                        detail: Some(one.path.clone().into()),
                        size: one.size,
                        level: SafetyLevel::from_risk(&one.risk),
                    })
                    .collect::<Vec<_>>();
                Ok((!items.is_empty()).then_some(Review {
                    removal: Removal::Storage { plan_id: preview.plan_id },
                    items,
                    note: None,
                    all: true,
                }))
            },
            cx,
        );
    }

    fn review_waiting(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(waiting) = self.found.as_ref().and_then(|found| found.waiting.get(index)) else {
            return;
        };
        let step = model::next_step(waiting);
        self.pending_review = Some(Review {
            removal: Removal::Waiting {
                app_id: waiting.program.app_id.clone(),
                close_running: step.close_running,
            },
            items: waiting
                .items
                .iter()
                .map(|one| ReviewItem {
                    id: one.item.id.clone(),
                    title: model::item_title(&one.item.kind, &one.item.path, None).into(),
                    detail: Some(one.item.path.clone().into()),
                    size: one.bytes,
                    level: SafetyLevel::CheckFirst,
                })
                .collect(),
            note: Some(step.why),
            all: true,
        });
        cx.notify();
    }

    fn review_broken(&mut self, cx: &mut Context<Self>) {
        let Some(found) = &self.found else { return };
        self.pending_review = Some(Review {
            removal: Removal::Broken,
            items: found.broken.clone(),
            note: None,
            all: false,
        });
        cx.notify();
    }

    fn show_review(&mut self, review: Review, window: &mut Window, cx: &mut Context<Self>) {
        let weak = cx.entity().downgrade();
        let removal = review.removal;
        let ticked = review.all.then(|| review.items.iter().map(|item| item.id.clone()).collect());
        let on_confirm = move |ids: Vec<String>, _: &mut Window, cx: &mut App| {
            let removal = removal.clone();
            let _ = weak.update(cx, |view, cx| view.remove(removal, ids, cx));
        };
        let sheet = cx.new(|cx| {
            ReviewSheet::with_ticked("Remove", review.items, ticked, on_confirm, cx).note(review.note)
        });
        ReviewSheet::open(sheet, window, cx);
    }

    /* ------------------------------------------------------------- remove */

    fn remove(&mut self, removal: Removal, ids: Vec<String>, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some("Removing… If Windows asks for permission, choose Yes.".into());
        self.notice = None;
        let core = core(cx);
        runtime::run(
            cx,
            async move {
                let host = core.host.clone();
                let state = &core.state;
                match removal {
                    Removal::App { app_id, plan_id } => {
                        commands::remove_leftovers(host, state, app_id, plan_id, ids, false).await.map(notice)
                    }
                    Removal::Waiting { app_id, close_running } => {
                        commands::retry_waiting_leftovers(host, state, app_id, ids, close_running).await.map(notice)
                    }
                    Removal::Broken => commands::remove_broken_entries(host, state, ids).await.map(notice),
                    Removal::Storage { plan_id } => {
                        commands::start_cleanup(host, state, plan_id, ids).await.map(|report| {
                            let (tone, title, body) = free_space_model::run_copy(RunFacts {
                                moved_bytes: report.space_moved,
                                moved_files: report.quarantined,
                                skipped_files: report.skipped,
                                failed_files: report.failed,
                            });
                            let tone = match tone {
                                RunTone::Done => Tone::Safe,
                                RunTone::Partial => Tone::Caution,
                                RunTone::Failed => Tone::Danger,
                            };
                            Notice { tone, title, body }
                        })
                    }
                }
            },
            |view, result, cx| {
                view.busy = None;
                view.notice = Some(result.unwrap_or_else(|why| Notice {
                    tone: Tone::Danger,
                    title: "Nothing was removed".into(),
                    body: why,
                }));
                view.check(cx);
            },
        );
        cx.notify();
    }

    fn forget(&mut self, app_id: &str, cx: &mut Context<Self>) {
        match commands::forget_waiting_leftovers(core(cx).host.clone(), app_id) {
            Ok(()) => {
                if let Some(found) = &mut self.found {
                    found.waiting.retain(|one| one.program.app_id != app_id);
                }
            }
            Err(why) => {
                self.notice = Some(Notice { tone: Tone::Danger, title: "Still on the list".into(), body: why })
            }
        }
        cx.notify();
    }

    pub fn on_host_event(&mut self, event: &HostEvent, cx: &mut Context<Self>) {
        if event.name != PROGRESS_EVENT || self.busy.is_none() {
            return;
        }
        if let Some(step) = event.payload.downcast_ref::<CleanupStep>() {
            self.busy = Some(
                format!("Removing {} of {}. If Windows asks for permission, choose Yes.", (step.done + 1).min(step.total), step.total)
                    .into(),
            );
            cx.notify();
        }
    }

    /* ------------------------------------------------------------- pieces */

    fn waiting_card(&self, waiting: &[WaitingLeftovers], cx: &mut Context<Self>) -> AnyElement {
        let p = *cx.palette();
        let busy = self.busy.is_some();
        let details_open = self.details_open;
        let rows = waiting.iter().enumerate().map(|(index, one)| {
            let step = model::next_step(one);
            let bytes = one.items.iter().map(|item| item.bytes).sum();
            let app_id = one.program.app_id.clone();
            div()
                .py_3()
                .border_t_1()
                .border_color(p.line_soft)
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(components::icon_tile(IconName::TriangleAlert, p.caution, p.caution_soft))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .child(
                                    ui::truncate(one.program.name.clone())
                                        .text_size(metrics::TEXT_BODY)
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(p.text_strong),
                                )
                                .child(ui::muted(
                                    format!("{} left. {}", model::summary(one.items.len(), bytes), step.why),
                                    cx,
                                )),
                        )
                        .child(
                            Button::new(SharedString::from(format!("waiting-hide-{index}")))
                                .label("Leave it")
                                .ghost()
                                .disabled(busy)
                                .on_click(cx.listener(move |view, _, _, cx| view.forget(&app_id, cx))),
                        )
                        .child(
                            Button::new(SharedString::from(format!("waiting-go-{index}")))
                                .label(step.button)
                                .when(index == 0, |button| button.primary())
                                .disabled(busy)
                                .on_click(cx.listener(move |view, _, _, cx| view.review_waiting(index, cx))),
                        ),
                )
                .when(details_open, |this| {
                    this.children(one.items.iter().map(|item| {
                        div()
                            .pl(px(44.))
                            .flex()
                            .flex_col()
                            .child(ui::mono(item.item.path.clone(), cx))
                            .children(item.detail.clone().map(|detail| ui::muted(detail, cx)))
                    }))
                })
        });
        let rows: Vec<_> = rows.collect();
        ui::card(cx)
            .flex()
            .flex_col()
            .gap_3()
            .child(ui::section_title("Still here", cx))
            .child(div().flex().flex_col().children(rows))
            .child(components::details_disclosure(
                "waiting-details",
                details_open,
                {
                    let view = cx.entity();
                    move |_, cx| {
                        view.update(cx, |view, cx| {
                            view.details_open = !view.details_open;
                            cx.notify();
                        })
                    }
                },
                || div().into_any_element(),
                cx,
            ))
            .into_any_element()
    }

    fn found_card(&self, found: &Found, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = *cx.palette();
        let idle = self.busy.is_none();
        let row = |id: String, glyph, title: String, subtitle: String, size: u64, cx: &mut Context<Self>| {
            components::plain_row(
                SharedString::from(id),
                Some(components::icon_tile(glyph, p.accent, p.accent_soft).into_any_element()),
                title,
                Some(subtitle.into()),
                (size > 0).then(|| format::bytes(size).into_any_element()),
                idle,
                cx,
            )
        };
        let mut rows: Vec<AnyElement> = Vec::new();
        for (index, app) in found.apps.iter().enumerate() {
            let (id, name) = (app.app_id.clone(), app.app_name.clone());
            rows.push(
                row(
                    format!("left-app-{index}"),
                    IconName::Package,
                    app.app_name.clone(),
                    format!("{} left behind", model::summary(app.candidates.len(), 0)),
                    app.total_size,
                    cx,
                )
                .on_click(cx.listener(move |view, _, _, cx| view.review_app(id.clone(), &name, cx)))
                .into_any_element(),
            );
        }
        if !found.storage.is_empty() {
            let mut tools: Vec<&str> = found.storage.iter().map(|one| one.tool.as_str()).collect();
            tools.dedup();
            let more = tools.len().saturating_sub(3);
            tools.truncate(3);
            let mut names = tools.join(", ");
            if more > 0 {
                names.push_str(&format!(" and {more} more"));
            }
            rows.push(
                row(
                    "left-storage".into(),
                    IconName::HardDrive,
                    "Storage from tools that are gone".into(),
                    names,
                    found.storage.iter().map(|one| one.size).sum(),
                    cx,
                )
                .on_click(cx.listener(|view, _, _, cx| view.review_storage(cx)))
                .into_any_element(),
            );
        }
        if !found.broken.is_empty() {
            rows.push(
                row(
                    "left-broken".into(),
                    IconName::Unplug,
                    "Broken entries".into(),
                    "Windows still lists or starts apps that are gone".into(),
                    0,
                    cx,
                )
                .on_click(cx.listener(|view, _, _, cx| view.review_broken(cx)))
                .into_any_element(),
            );
        }
        (!rows.is_empty())
            .then(|| {
                ui::card(cx)
                    .p_2()
                    .flex()
                    .flex_col()
                    .child(ui::section_title("From apps that are gone", cx).px_3().pt_3().pb_1())
                    .children(rows)
                    .into_any_element()
            })
    }

    fn name_card(&self, cx: &mut Context<Self>) -> impl IntoElement {
        ui::card(cx)
            .flex()
            .flex_col()
            .gap_3()
            .child(ui::section_title("Removed an app before you had Cyron?", cx))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(div().flex_1().child(Input::new(&self.name)))
                    .child(
                        Button::new("left-look")
                            .label("Look for it")
                            .disabled(self.busy.is_some())
                            .on_click(cx.listener(|view, _, _, cx| view.look_for_name(cx))),
                    ),
            )
    }
}

fn app_review(report: LeftoverScanReport) -> Option<Review> {
    if report.candidates.is_empty() {
        return None;
    }
    let mut note = Vec::new();
    if !report.running.is_empty() {
        note.push(format!(
            "Cyron closes {} first, so save your work in it.",
            report.running.join(", ")
        ));
    }
    if report.candidates.iter().any(|one| one.needs_admin) {
        note.push("Windows will ask for your permission once.".into());
    }
    Some(Review {
        removal: Removal::App { app_id: report.app_id, plan_id: report.plan_id },
        items: report
            .candidates
            .into_iter()
            .map(|one| ReviewItem {
                title: model::item_title(&one.kind, &one.path, one.label.as_deref()).into(),
                detail: Some(one.path.into()),
                id: one.id,
                size: one.size,
                level: SafetyLevel::from_risk(&one.risk),
            })
            .collect(),
        note: (!note.is_empty()).then(|| note.join(" ")),
        all: false,
    })
}

fn broken_items(report: DeadEntryScanReport) -> Vec<ReviewItem> {
    let item = |id: String, title: String, detail: String| ReviewItem {
        id,
        title: title.into(),
        detail: Some(detail.into()),
        size: 0,
        level: SafetyLevel::SafeToRemove,
    };
    let startup = report
        .startup
        .into_iter()
        .filter(|one| !one.is_protected)
        .map(|one| item(one.id, format!("Starts with Windows: {}", one.name), one.command));
    let listed = report.registry.into_iter().map(|one| {
        item(one.app_id, format!("In Windows' list of apps: {}", one.display_name), one.registry_key_path)
    });
    startup.chain(listed).collect()
}

fn notice(outcome: CleanupOutcome) -> Notice {
    let copy = model::result_copy(&outcome);
    Notice { tone: if copy.done { Tone::Safe } else { Tone::Caution }, title: copy.title, body: copy.body }
}

impl Render for LeftoversView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(review) = self.pending_review.take() {
            self.show_review(review, window, cx);
        }
        let found = self.found.take();
        let mut content = div().child(ui::page_header(
            "Leftovers",
            "What removed apps left on this PC.",
            Some(
                Button::new("left-check")
                    .label("Check again")
                    .loading(self.checking && found.is_some())
                    .disabled(self.checking || self.busy.is_some())
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.notice = None;
                        view.check(cx)
                    }))
                    .into_any_element(),
            ),
            cx,
        ));
        if let Some(busy) = &self.busy {
            content = content.child(
                ui::card(cx)
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(Spinner::new().small())
                    .child(div().text_size(metrics::TEXT_BODY).child(busy.clone())),
            );
        }
        if let Some(notice) = &self.notice {
            content = content.child(ui::banner(notice.tone, notice.title.clone(), notice.body.clone(), cx));
        }
        match &found {
            None => {
                content = content.child(
                    ui::card(cx)
                        .flex()
                        .flex_col()
                        .gap_4()
                        .child(ui::muted("Looking for what removed apps left behind…", cx))
                        .children((0..3).map(|_| ui::skeleton(520., 36., cx))),
                )
            }
            Some(found) => {
                if !found.waiting.is_empty() {
                    content = content.child(self.waiting_card(&found.waiting, cx));
                }
                let card = self.found_card(found, cx);
                if card.is_none() && found.waiting.is_empty() && found.problems.is_empty() {
                    content = content.child(ui::card(cx).child(ui::empty_state(
                        IconName::CircleCheck,
                        "No leftovers",
                        "Apps you removed left nothing behind.",
                        None,
                        cx,
                    )));
                }
                content = content.children(card);
                if !found.problems.is_empty() {
                    content = content.child(ui::banner(
                        Tone::Caution,
                        "Cyron couldn't check everything",
                        found.problems.join(" "),
                        cx,
                    ));
                }
            }
        }
        self.found = found;
        ui::page("leftovers-scroll", content.child(self.name_card(cx)))
    }
}
