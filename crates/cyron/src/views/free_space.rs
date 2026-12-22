//! Free up space: one figure, one button, four groups.
//!
//! Opening the screen reads the cache inventory (read-only) and sorts what it
//! finds into AI tools, Coding projects, Browsers and Windows. Each group row
//! opens a sheet with its locations and checkboxes. Review and clean measures
//! the ticked locations with a server-held plan, shows them in the shared
//! Review sheet, and only then moves files to Recently removed.
//!
//! The rules (what is listed, what starts ticked, what can never be ticked,
//! the totals and the result words) live in `free_space_model.rs`, which is
//! unit-tested without a window.

use std::collections::HashMap;

use cyron_core::caches::CacheTarget;
use cyron_core::cleanup::{CleanupPreview, CleanupProgress, CleanupReport, CLEANUP_EVENT};
use cyron_core::commands;
use cyron_core::host::HostEvent;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Disableable, Icon, Placement, Sizable, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    div, px, AnyElement, App, AppContext, Context, Entity, FocusHandle, FontWeight,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Window,
};

use crate::category::Category;
use crate::components;
use crate::format;
use crate::free_space_model::{self as model, CleanItem, RunFacts, RunTone, Selection};
use crate::plain_copy;
use crate::review_sheet::{self, ReviewItem};
use crate::runtime::{self, core, Preferences};
use crate::safety::SafetyLevel;
use crate::theme::{metrics, PaletteExt, Tone};
use crate::ui;

/// The words and paths for one listed location.
#[derive(Clone, Debug)]
struct ItemInfo {
    title: SharedString,
    sentence: SharedString,
    /// The backend's own description and path, for Show details.
    note: SharedString,
    path: SharedString,
}

impl ItemInfo {
    fn from_target(target: &CacheTarget) -> Self {
        let plain = plain_copy::for_cache(&target.id);
        Self {
            title: plain
                .map(|words| SharedString::from(words.title))
                .unwrap_or_else(|| {
                    format!("{} {}", target.tool, target.label.to_lowercase()).into()
                }),
            sentence: plain
                .map(|words| SharedString::from(words.sentence))
                .unwrap_or_else(|| target.note.clone().into()),
            note: target.note.clone().into(),
            path: target.path.clone().into(),
        }
    }
}

enum Scan {
    Running,
    Done,
    Failed(String),
}

/// Where a cleaning run stands.
enum Run {
    Idle,
    /// Measuring the ticked locations before the Review sheet opens.
    Measuring,
    /// Building a fresh plan because the choice changed in the sheet.
    Preparing,
    Moving {
        files: u64,
        total: u64,
        current: Option<SharedString>,
    },
    Finished {
        tone: RunTone,
        title: SharedString,
        body: SharedString,
    },
    Error {
        title: SharedString,
        body: SharedString,
    },
}

impl Run {
    fn busy(&self) -> bool {
        matches!(self, Run::Measuring | Run::Preparing | Run::Moving { .. })
    }
}

pub struct FreeSpaceView {
    /// Bumped by every scan, so a late result never replaces a newer one.
    generation: u64,
    scan: Scan,
    items: Vec<CleanItem>,
    info: HashMap<String, ItemInfo>,
    selection: Selection,
    /// Locations whose program is gone; they are counted on Leftovers.
    left_behind: (usize, u64),
    warnings: Vec<String>,
    scanned_at: Option<u64>,
    reset_on_next_scan: bool,
    run: Run,
    /// A measured plan waiting for the next render to open the Review sheet.
    pending_review: Option<CleanupPreview>,
    details_open: bool,
}

impl FreeSpaceView {
    pub fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut view = Self {
            generation: 0,
            scan: Scan::Running,
            items: Vec::new(),
            info: HashMap::new(),
            selection: Selection::default(),
            left_behind: (0, 0),
            warnings: Vec::new(),
            scanned_at: None,
            reset_on_next_scan: false,
            run: Run::Idle,
            pending_review: None,
            details_open: false,
        };
        view.start_scan(cx);
        view
    }

    /* --------------------------------------------------------------- scan */

    fn start_scan(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        let generation = self.generation;
        self.scan = Scan::Running;
        runtime::run(cx, commands::list_caches(None), move |view, result, _| {
            if view.generation != generation {
                return;
            }
            match result {
                Ok(inventory) => view.take_inventory(inventory.targets, inventory.warnings),
                Err(reason) => view.scan = Scan::Failed(reason),
            }
        });
        cx.notify();
    }

    fn take_inventory(&mut self, targets: Vec<CacheTarget>, warnings: Vec<String>) {
        let mut found: Vec<(CleanItem, ItemInfo)> = targets
            .iter()
            .filter(|target| target.exists)
            .map(|target| {
                (
                    CleanItem::from_backend(
                        target.id.clone(),
                        &target.category,
                        &target.tool,
                        &target.risk,
                        &target.install_state,
                        target.size,
                    ),
                    ItemInfo::from_target(target),
                )
            })
            .collect();
        self.left_behind = found
            .iter()
            .filter(|(item, _)| item.left_behind)
            .fold((0, 0u64), |(count, bytes), (item, _)| {
                (count + 1, bytes.saturating_add(item.size))
            });
        found.retain(|(item, _)| !item.left_behind);
        // Group order first, then what can be removed before what is kept,
        // then largest first. The Review sheet keeps this order.
        found.sort_by(|(a, _), (b, _)| {
            group_rank(a.category)
                .cmp(&group_rank(b.category))
                .then(a.level.selectable().cmp(&b.level.selectable()).reverse())
                .then(b.size.cmp(&a.size))
        });
        self.info = found
            .iter()
            .map(|(item, info)| (item.id.clone(), info.clone()))
            .collect();
        self.items = model::listed(found.into_iter().map(|(item, _)| item).collect());
        if self.reset_on_next_scan {
            self.reset_on_next_scan = false;
            self.selection.reset(&self.items);
        } else {
            self.selection.merge(&self.items);
        }
        self.warnings = warnings;
        self.scanned_at = Some(format::now_secs());
        self.scan = Scan::Done;
    }

    /* ---------------------------------------------------------- selection */

    fn set_ticked(&mut self, id: &str, on: bool, cx: &mut Context<Self>) {
        if self.run.busy() {
            return;
        }
        if self.selection.set(&self.items, id, on) {
            cx.notify();
        }
    }

    fn set_group(&mut self, category: Category, on: bool, cx: &mut Context<Self>) {
        if self.run.busy() {
            return;
        }
        self.selection.set_group(&self.items, category, on);
        cx.notify();
    }

    fn open_group(&mut self, category: Category, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.entity();
        let sheet = cx.new(|cx| GroupSheet::new(view, category, cx));
        window.open_sheet_at(Placement::Right, cx, move |base, _, _| {
            base.size(px(560.)).pb_4().child(sheet.clone())
        });
    }

    /* ----------------------------------------------------------- cleaning */

    /// Measures the ticked locations with a fresh, server-held plan, then
    /// opens the Review sheet on exactly what the plan found.
    fn review(&mut self, cx: &mut Context<Self>) {
        if self.run.busy() {
            return;
        }
        let ids: Vec<String> = self
            .selection
            .ids(&self.items)
            .into_iter()
            .map(str::to_string)
            .collect();
        if ids.is_empty() {
            return;
        }
        self.run = Run::Measuring;
        let core = core(cx);
        runtime::run(
            cx,
            async move { commands::preview_cleanup(&core.state, ids, None).await },
            |view, result, _| match result {
                Ok(preview) => {
                    view.run = Run::Idle;
                    view.pending_review = Some(preview);
                }
                Err(reason) => {
                    view.run = Run::Error {
                        title: "Cyron couldn't measure these files".into(),
                        body: reason.into(),
                    };
                }
            },
        );
        cx.notify();
    }

    /// Opens the Review sheet for the plan that just came back. Runs from
    /// render, where a window is at hand.
    fn show_review(
        &mut self,
        preview: CleanupPreview,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let items: Vec<ReviewItem> = preview
            .targets
            .iter()
            .filter(|target| target.includable)
            .map(|target| {
                let info = self.info.get(&target.id);
                ReviewItem {
                    id: target.id.clone(),
                    title: info
                        .map(|info| info.title.clone())
                        .unwrap_or_else(|| target.label.clone().into()),
                    detail: Some(files_text(target.file_count).into()),
                    size: target.size,
                    level: SafetyLevel::from_risk(&target.risk),
                }
            })
            .collect();
        let plan_id = preview.plan_id.clone();
        let planned: Vec<String> = preview
            .targets
            .iter()
            .map(|target| target.id.clone())
            .collect();
        let expires_at = preview.expires_at;
        let weak = cx.entity().downgrade();
        let on_confirm = move |ids: Vec<String>, _: &mut Window, cx: &mut App| {
            let _ = weak.update(cx, |view, cx| {
                view.clean(plan_id.clone(), planned.clone(), expires_at, ids, cx)
            });
        };
        // Cancel in the sheet just closes it; nothing here changed.
        review_sheet::review_chosen("Clean up", items, on_confirm, window, cx);
    }

    /// Runs the plan the user confirmed. If they changed the ticks in the
    /// sheet, or the plan expired, Cyron measures that exact choice again
    /// first: a plan is only ever used for the selection it measured.
    fn clean(
        &mut self,
        plan_id: String,
        planned: Vec<String>,
        expires_at: u64,
        ids: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        let same = {
            let mut a = planned.clone();
            let mut b = ids.clone();
            a.sort();
            b.sort();
            a == b
        };
        let fresh = format::now_secs() + 5 < expires_at;
        self.run = if same && fresh {
            Run::Moving {
                files: 0,
                total: 0,
                current: None,
            }
        } else {
            Run::Preparing
        };
        let core = core(cx);
        runtime::run(
            cx,
            async move {
                let plan_id = if same && fresh {
                    plan_id
                } else {
                    commands::preview_cleanup(&core.state, ids.clone(), None)
                        .await?
                        .plan_id
                };
                commands::start_cleanup(core.host.clone(), &core.state, plan_id, ids).await
            },
            |view, result: Result<CleanupReport, String>, cx| view.finish(result, cx),
        );
        cx.notify();
    }

    fn finish(&mut self, result: Result<CleanupReport, String>, cx: &mut Context<Self>) {
        self.run = match result {
            Ok(report) => {
                let (tone, title, body) = model::run_copy(RunFacts {
                    moved_bytes: report.space_moved,
                    moved_files: report.quarantined,
                    skipped_files: report.skipped,
                    failed_files: report.failed,
                });
                Run::Finished {
                    tone,
                    title: title.into(),
                    body: body.into(),
                }
            }
            Err(reason) => Run::Error {
                title: "Cleaning didn't start".into(),
                body: reason.into(),
            },
        };
        // Sizes changed; check again and start from the defaults.
        self.reset_on_next_scan = true;
        self.start_scan(cx);
    }

    /// Progress from the backend while files move.
    pub fn on_host_event(&mut self, event: &HostEvent, cx: &mut Context<Self>) {
        if event.name != CLEANUP_EVENT {
            return;
        }
        let Some(progress) = event.payload.downcast_ref::<CleanupProgress>() else {
            return;
        };
        if !matches!(self.run, Run::Moving { .. } | Run::Preparing) {
            return;
        }
        let paths: Vec<(String, String)> = self
            .info
            .iter()
            .map(|(id, info)| (id.clone(), info.path.to_string()))
            .collect();
        let current = model::item_for_path(&paths, &progress.current_path)
            .and_then(|id| self.info.get(id))
            .map(|info| info.title.clone());
        self.run = Run::Moving {
            files: progress.files,
            total: progress.total_files,
            current,
        };
        cx.notify();
    }

    fn dismiss_result(&mut self, cx: &mut Context<Self>) {
        if matches!(self.run, Run::Finished { .. } | Run::Error { .. }) {
            self.run = Run::Idle;
            cx.notify();
        }
    }

    /* ------------------------------------------------------------- pieces */

    fn hero(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = *cx.palette();
        let ticked = self.selection.bytes(&self.items);
        let check_first = self.selection.check_first_count(&self.items);
        let busy = self.run.busy();

        let (figure, caption): (AnyElement, SharedString) = match &self.scan {
            Scan::Running if self.scanned_at.is_none() => (
                ui::skeleton(180., 40., cx).into_any_element(),
                "Looking for space you can free…".into(),
            ),
            Scan::Failed(reason) if self.scanned_at.is_none() => (
                div()
                    .text_size(px(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.text_strong)
                    .child("Cyron couldn't check this PC")
                    .into_any_element(),
                reason.clone().into(),
            ),
            _ if self
                .items
                .iter()
                .all(|item| !item.level.selectable() || item.size == 0) =>
            {
                (
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_size(px(20.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text_strong)
                        .child(Icon::new(IconName::CircleCheck).text_color(p.safe))
                        .child("Your PC looks tidy.")
                        .into_any_element(),
                    "Nothing here needs cleaning right now.".into(),
                )
            }
            _ => (
                div()
                    .flex()
                    .items_baseline()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(40.))
                            .line_height(px(46.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if ticked > 0 {
                                p.text_strong
                            } else {
                                p.text_faint
                            })
                            .child(format::bytes(ticked)),
                    )
                    .child(
                        div()
                            .text_size(metrics::TEXT_BODY)
                            .text_color(p.text_muted)
                            .child(if check_first > 0 || ticked == 0 {
                                "selected"
                            } else {
                                "safe to remove"
                            }),
                    )
                    .into_any_element(),
                if ticked == 0 {
                    "Nothing is ticked. Open a group below to choose what to remove.".into()
                } else if check_first > 0 {
                    format!(
                        "Includes {} {} marked Check first.",
                        check_first,
                        if check_first == 1 { "item" } else { "items" }
                    )
                    .into()
                } else {
                    "These rebuild by themselves. You can put anything back afterwards.".into()
                },
            ),
        };

        let failed_first = matches!(self.scan, Scan::Failed(_)) && self.scanned_at.is_none();
        let primary: AnyElement = if failed_first {
            Button::new("free-try-again")
                .label("Try again")
                .primary()
                .on_click(cx.listener(|view, _, _, cx| view.start_scan(cx)))
                .into_any_element()
        } else {
            Button::new("free-review")
                .label("Review and clean")
                .primary()
                .large()
                .h(px(40.))
                .px_5()
                .loading(matches!(self.run, Run::Measuring))
                .disabled(ticked == 0 || busy || self.scanned_at.is_none())
                .on_click(cx.listener(|view, _, _, cx| view.review(cx)))
                .into_any_element()
        };
        let rescanning = matches!(self.scan, Scan::Running) && self.scanned_at.is_some();

        ui::card(cx)
            .p_6()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_end()
                    .justify_between()
                    .gap_4()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .min_w_0()
                            .child(figure)
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .text_color(p.text_muted)
                                    .child(caption),
                            ),
                    )
                    .child(div().flex_none().child(primary)),
            )
            .when(!failed_first && self.scanned_at.is_some(), |this| {
                this.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .text_size(px(12.))
                        .text_color(p.text_faint)
                        .child(if rescanning {
                            SharedString::from("Checking again…")
                        } else {
                            self.scanned_at
                                .map(|at| {
                                    format!(
                                        "Checked {}",
                                        format::relative_time(at, format::now_secs()).to_lowercase()
                                    )
                                    .into()
                                })
                                .unwrap_or_default()
                        })
                        .when(!rescanning && !busy, |this| {
                            this.child(
                                components::text_link("free-rescan", "Check again", None, cx)
                                    .on_click(cx.listener(|view, _, _, cx| view.start_scan(cx))),
                            )
                        }),
                )
            })
            .when_some(
                match &self.scan {
                    Scan::Failed(reason) if self.scanned_at.is_some() => Some(reason.clone()),
                    _ => None,
                },
                |this, reason| {
                    this.child(ui::inline_error(
                        format!("Checking again didn't work, so these figures are from before. {reason}"),
                        cx,
                    ))
                },
            )
            .into_any_element()
    }

    fn run_panel(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = *cx.palette();
        match &self.run {
            Run::Idle | Run::Measuring => None,
            Run::Preparing => {
                Some(progress_card("Getting ready…", None, None, cx).into_any_element())
            }
            Run::Moving {
                files,
                total,
                current,
            } => {
                let ratio = if *total > 0 {
                    Some(*files as f64 / *total as f64)
                } else {
                    None
                };
                let line = if *total > 0 {
                    format!(
                        "{} of {} files",
                        format::count(*files),
                        format::count(*total)
                    )
                } else {
                    "Starting…".into()
                };
                let now = current.clone().map(|title| format!("Now: {title}"));
                Some(
                    progress_card(
                        "Moving files to Recently removed…",
                        ratio,
                        Some(now.map(|now| format!("{line} · {now}")).unwrap_or(line)),
                        cx,
                    )
                    .into_any_element(),
                )
            }
            Run::Finished { tone, title, body } => {
                let tone = match tone {
                    RunTone::Done => Tone::Safe,
                    RunTone::Partial => Tone::Caution,
                    RunTone::Failed => Tone::Danger,
                };
                Some(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(ui::banner(tone, title.clone(), body.clone(), cx))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_4()
                                .px_1()
                                .child(
                                    components::text_link(
                                        "free-open-removed",
                                        "Open Recently removed",
                                        None,
                                        cx,
                                    )
                                    .on_click(
                                        |_, window, cx| {
                                            window.dispatch_action(
                                                Box::new(crate::shell::GoHistory),
                                                cx,
                                            )
                                        },
                                    ),
                                )
                                .child(
                                    div()
                                        .id("free-dismiss")
                                        .text_size(px(13.))
                                        .text_color(p.text_muted)
                                        .cursor_pointer()
                                        .hover(|style| style.text_color(p.text_strong))
                                        .child("Dismiss")
                                        .on_click(
                                            cx.listener(|view, _, _, cx| view.dismiss_result(cx)),
                                        ),
                                ),
                        )
                        .into_any_element(),
                )
            }
            Run::Error { title, body } => Some(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(ui::banner(Tone::Danger, title.clone(), body.clone(), cx))
                    .child(
                        div().px_1().child(
                            div()
                                .id("free-dismiss-error")
                                .text_size(px(13.))
                                .text_color(p.text_muted)
                                .cursor_pointer()
                                .hover(|style| style.text_color(p.text_strong))
                                .child("Dismiss")
                                .on_click(cx.listener(|view, _, _, cx| view.dismiss_result(cx))),
                        ),
                    )
                    .into_any_element(),
            ),
        }
    }

    fn groups(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = *cx.palette();
        let loading = self.scanned_at.is_none() && matches!(self.scan, Scan::Running);
        let rows = Category::ALL.into_iter().map(|category| {
            let summary = model::group_summary(&self.items, &self.selection, category);
            let opens = !loading && summary.listed > 0;
            let subtitle: SharedString = if loading {
                "Checking…".into()
            } else if summary.listed == 0 {
                "Nothing found".into()
            } else if summary.removable == 0 && summary.kept_bytes > 0 {
                "Nothing to clean. What's here is kept safe.".into()
            } else if summary.removable == 0 {
                "Nothing to clean right now.".into()
            } else {
                category.explanation().into()
            };
            let trailing: Option<AnyElement> = if loading {
                Some(ui::skeleton(64., 14., cx).into_any_element())
            } else if summary.removable == 0 {
                None
            } else if summary.ticked == 0 {
                Some(
                    div()
                        .text_color(p.text_faint)
                        .child("None selected")
                        .into_any_element(),
                )
            } else {
                Some(
                    div()
                        .flex()
                        .flex_col()
                        .items_end()
                        .child(format::bytes(summary.ticked_bytes))
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(p.text_faint)
                                .child(format!("{} of {}", summary.ticked, summary.removable)),
                        )
                        .into_any_element(),
                )
            };
            let row = components::plain_row(
                SharedString::from(format!("free-group-{}", group_rank(category))),
                Some(components::category_tile(category, cx).into_any_element()),
                category.label(),
                Some(subtitle),
                trailing,
                opens,
                cx,
            );
            if opens {
                row.on_click(
                    cx.listener(move |view, _, window, cx| view.open_group(category, window, cx)),
                )
                .into_any_element()
            } else {
                row.into_any_element()
            }
        });
        ui::card(cx)
            .p_2()
            .flex()
            .flex_col()
            .children(rows)
            .into_any_element()
    }

    fn details(&self, cx: &App) -> AnyElement {
        let p = *cx.palette();
        let kept: u64 = self
            .items
            .iter()
            .filter(|item| !item.level.selectable())
            .map(|item| item.size)
            .fold(0u64, u64::saturating_add);
        let mut rows = div().flex().flex_col().gap_2();
        rows = rows
            .child(ui::key_value("Kept safe", format::bytes(kept), cx))
            .child(ui::key_value(
                "Safe to remove",
                format::bytes(model::safe_bytes(&self.items)),
                cx,
            ));
        if self.left_behind.0 > 0 {
            rows = rows.child(ui::key_value(
                "From programs that are gone",
                format!(
                    "{} in {} {}, counted on Leftovers",
                    format::bytes(self.left_behind.1),
                    self.left_behind.0,
                    if self.left_behind.0 == 1 {
                        "place"
                    } else {
                        "places"
                    }
                ),
                cx,
            ));
        }
        rows = rows.child(
            div()
                .text_size(px(12.))
                .text_color(p.text_muted)
                .child("Open a group to see where each location is on disk."),
        );
        if !self.warnings.is_empty() {
            rows = rows.child(
                div()
                    .pt_2()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(ui::section_title("Couldn't measure everything", cx))
                    .children(
                        self.warnings
                            .iter()
                            .map(|warning| ui::muted(warning.clone(), cx)),
                    ),
            );
        }
        ui::card(cx).child(rows).into_any_element()
    }
}

fn group_rank(category: Category) -> usize {
    Category::ALL
        .iter()
        .position(|candidate| *candidate == category)
        .unwrap_or(Category::ALL.len())
}

fn files_text(count: u64) -> String {
    match count {
        0 => "Empty".into(),
        1 => "1 file".into(),
        n => format!("{} files", format::count(n)),
    }
}

fn progress_card(
    title: &'static str,
    ratio: Option<f64>,
    line: Option<String>,
    cx: &App,
) -> gpui_kit::Div {
    let p = *cx.palette();
    ui::card(cx)
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .text_size(metrics::TEXT_BODY)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text_strong)
                .child(title),
        )
        .child(ui::meter(ratio.unwrap_or(0.04), p.accent, cx))
        .when_some(line, |this, line| {
            this.child(
                ui::truncate(line)
                    .text_size(px(12.))
                    .text_color(p.text_muted),
            )
        })
}

impl Render for FreeSpaceView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(preview) = self.pending_review.take() {
            self.show_review(preview, window, cx);
        }
        let p = *cx.palette();
        let hero = self.hero(cx);
        let run_panel = self.run_panel(cx);
        let groups = self.groups(cx);
        let details_body = self.details(cx);
        let entity = cx.entity();
        let details = components::details_disclosure(
            "free-details",
            self.details_open,
            move |_, cx| {
                entity.update(cx, |view, cx| {
                    view.details_open = !view.details_open;
                    cx.notify();
                })
            },
            move || details_body,
            cx,
        );
        let left_behind = self.left_behind;

        ui::page("free-space-scroll", div()
                    .child(ui::page_header(
                        "Free up space",
                        "Files your apps can make again, sorted into four groups.",
                        None,
                        cx,
                    ))
                    .child(hero)
                    .children(run_panel)
                    .child(groups)
                    .when(left_behind.0 > 0 && self.scanned_at.is_some(), |this| {
                        this.child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap_2()
                                .px_1()
                                .text_size(px(13.))
                                .text_color(p.text_muted)
                                .child(format!(
                                    "{} more {} from programs that are gone.",
                                    format::bytes(left_behind.1),
                                    if left_behind.0 == 1 { "is" } else { "are" }
                                ))
                                .child(
                                    components::text_link(
                                        "free-to-leftovers",
                                        "Leftovers",
                                        None,
                                        cx,
                                    )
                                    .on_click(
                                        |_, window, cx| {
                                            window.dispatch_action(
                                                Box::new(crate::shell::GoLeftovers),
                                                cx,
                                            )
                                        },
                                    ),
                                ),
                        )
                    })
                    .when(self.scanned_at.is_some(), |this| this.child(details))
                    .when(cx.global::<Preferences>().show_advanced, |this| this.child(tools(cx)))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(p.text_faint)
                            .child("Checking only reads. Nothing moves until you review it."),
                    ),
            )
    }
}

/// The deeper tools, one level down for people who asked for them.
fn tools(cx: &App) -> AnyElement {
    let p = *cx.palette();
    let row = |id: &'static str, icon, title: &'static str, note: &'static str| {
        components::plain_row(
            id,
            Some(components::icon_tile(icon, p.text_muted, p.fill).into_any_element()),
            title,
            Some(note.into()),
            None,
            true,
            cx,
        )
    };
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(ui::section_title("More ways to find space", cx))
        .child(
            ui::card(cx)
                .p_2()
                .child(
                    row("tool-map", IconName::ChartPie, "Disk map", "See what takes up the most room.")
                        .on_click(|_, w, cx| w.dispatch_action(Box::new(crate::shell::OpenDiskMap), cx)),
                )
                .child(
                    row("tool-copies", IconName::Copy, "Duplicate files", "Find files you have more than once.")
                        .on_click(|_, w, cx| w.dispatch_action(Box::new(crate::shell::OpenDuplicates), cx)),
                )
                .child(
                    row(
                        "tool-projects",
                        IconName::CodeXml,
                        "Project build files",
                        "What your coding projects can make again.",
                    )
                    .on_click(|_, w, cx| w.dispatch_action(Box::new(crate::shell::OpenProjects), cx)),
                ),
        )
        .into_any_element()
}

/* ------------------------------------------------------------ group sheet */

/// The locations in one group, with checkboxes. It reads and writes the
/// screen's selection, so the row totals update as boxes change.
pub struct GroupSheet {
    view: Entity<FreeSpaceView>,
    category: Category,
    details_open: bool,
    done_focus: FocusHandle,
    focused_once: bool,
    _observe: Subscription,
}

impl GroupSheet {
    fn new(view: Entity<FreeSpaceView>, category: Category, cx: &mut Context<Self>) -> Self {
        let observe = cx.observe(&view, |_, _, cx| cx.notify());
        Self {
            view,
            category,
            details_open: false,
            done_focus: cx.focus_handle(),
            focused_once: false,
            _observe: observe,
        }
    }
}

struct SheetRow {
    id: String,
    level: SafetyLevel,
    ticked: bool,
    size: u64,
    info: Option<ItemInfo>,
}

impl Render for GroupSheet {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.focused_once {
            self.focused_once = true;
            self.done_focus.focus(window, cx);
        }
        let p = *cx.palette();
        let category = self.category;
        let (rows, summary, busy) = {
            let view = self.view.read(cx);
            let rows: Vec<SheetRow> = view
                .items
                .iter()
                .filter(|item| item.category == category)
                .map(|item| SheetRow {
                    id: item.id.clone(),
                    level: item.level,
                    ticked: view.selection.is_ticked(&item.id),
                    size: item.size,
                    info: view.info.get(&item.id).cloned(),
                })
                .collect();
            (
                rows,
                model::group_summary(&view.items, &view.selection, category),
                view.run.busy(),
            )
        };
        let (removable, kept): (Vec<SheetRow>, Vec<SheetRow>) =
            rows.into_iter().partition(|row| row.level.selectable());
        let all_ticked = summary.removable > 0 && summary.ticked >= summary.removable;
        let details_open = self.details_open;
        let view = self.view.clone();

        let row_element = |row: SheetRow, cx: &mut Context<Self>| -> AnyElement {
            let title = row
                .info
                .as_ref()
                .map(|info| info.title.clone())
                .unwrap_or_else(|| row.id.clone().into());
            let sentence = row.info.as_ref().map(|info| info.sentence.clone());
            let id = row.id.clone();
            let view = view.clone();
            let check = components::check_row(
                SharedString::from(format!("group-{}", row.id)),
                row.level,
                row.ticked,
                title,
                sentence,
                format::bytes(row.size),
                move |on, _, cx| view.update(cx, |view, cx| view.set_ticked(&id, on, cx)),
                cx,
            );
            let path_lines = row.info.filter(|_| details_open).map(|info| {
                div()
                    .pl(px(44.))
                    .pr_3()
                    .pb_2()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(ui::mono(info.path.clone(), cx))
                    .child(ui::muted(info.note.clone(), cx))
            });
            div()
                .flex()
                .flex_col()
                .child(check)
                .children(path_lines)
                .into_any_element()
        };

        let mut list = div()
            .id("group-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col();
        for row in removable {
            list = list.child(row_element(row, cx));
        }
        if !kept.is_empty() {
            list = list.child(
                div()
                    .pt_3()
                    .pb_1()
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_size(px(12.))
                    .text_color(p.text_muted)
                    .child(components::safety_label(SafetyLevel::KeptSafe, cx))
                    .child(SafetyLevel::KeptSafe.hint()),
            );
            for row in kept {
                list = list.child(row_element(row, cx));
            }
        }

        let toggle_all = {
            let view = self.view.clone();
            components::text_link(
                "group-toggle-all",
                if all_ticked { "Untick all" } else { "Tick all" },
                None,
                cx,
            )
            .on_click(move |_, _, cx| {
                view.update(cx, |view, cx| view.set_group(category, !all_ticked, cx))
            })
        };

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
                    .child(components::category_tile(category, cx))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(px(20.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.text_strong)
                                    .child(category.label()),
                            )
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .text_color(p.text_muted)
                                    .child(category.explanation()),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .text_size(metrics::TEXT_BODY)
                            .text_color(p.text)
                            .child(if summary.ticked == 0 {
                                "Nothing ticked".to_string()
                            } else {
                                format!(
                                    "{} ticked · {}",
                                    summary.ticked,
                                    format::bytes(summary.ticked_bytes)
                                )
                            }),
                    )
                    .when(summary.removable > 0 && !busy, |this| {
                        this.child(toggle_all)
                    }),
            )
            .child(list)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(components::details_disclosure(
                        "group-details",
                        details_open,
                        {
                            let sheet = cx.entity();
                            move |_, cx| {
                                sheet.update(cx, |sheet, cx| {
                                    sheet.details_open = !sheet.details_open;
                                    cx.notify();
                                })
                            }
                        },
                        || div().into_any_element(),
                        cx,
                    ))
                    .child(
                        Button::new("group-done")
                            .label("Done")
                            .small()
                            .track_focus(&self.done_focus)
                            .on_click(|_, window, cx| window.close_sheet(cx)),
                    ),
            )
    }
}
