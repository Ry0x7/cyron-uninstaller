//! Uninstalling one program, from the first question to the last leftover.
//!
//! One sheet walks through it: what will happen, closing the program if it is
//! open, the program's own uninstaller (or Windows, Steam, or Cyron's own
//! search when there is none), then what it left behind. The backend decides
//! everything that matters: each step runs a server-held, single-use plan,
//! and a program only counts as gone when Windows stops listing it.
//!
//! The Apps page owns the flow, not the sheet. Closing the sheet while an
//! uninstaller is open loses nothing: the page shows where it stands and can
//! bring the sheet back.

use std::collections::HashSet;

use cyron_core::apps::InstalledApp;
use cyron_core::commands;
use cyron_core::leftovers::{BrokenEntryPlan, LeftoverCandidate, LeftoverCleanReport, LeftoverScanReport};
use cyron_core::process::AppProcess;
use cyron_core::store::StoreUninstallPlan;
use cyron_core::uninstall::UninstallPlan;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, Icon, Placement, WindowExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    div, px, AnyElement, App, Context, Entity, EventEmitter, FontWeight, InteractiveElement,
    IntoElement, ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Window,
};

use crate::apps_model::{self as model, Outcome, Removal};
use crate::runtime::{self, core};
use crate::safety::{SafetyLevel, REVIEW_REASSURANCE};
use crate::theme::{metrics, PaletteExt, Tone};
use crate::{components, format, ui};

/// The Apps page reloads its list when something may have changed.
pub enum FlowEvent {
    InventoryChanged,
}

/// The backend plan behind the button on the first step.
enum Plan {
    /// Steam and "find its files" need none.
    NotNeeded,
    Preparing,
    Uninstaller(UninstallPlan),
    Store(StoreUninstallPlan),
    Listing(BrokenEntryPlan),
    Failed(String),
}

enum Step {
    Review,
    /// An uninstaller, or Windows, is working.
    Removing,
    /// Steam has the game's page open; only the user can confirm there.
    WaitingForSteam,
    Result(Outcome),
    Finding,
    Leftovers(LeftoverScanReport),
    Moving,
    Done {
        tone: Tone,
        title: SharedString,
        body: SharedString,
        problems: Vec<String>,
    },
}

pub struct UninstallFlow {
    app: InstalledApp,
    removal: Removal,
    /// Looking for files without running the uninstaller first.
    files_only: bool,
    quiet: bool,
    plan: Plan,
    /// Bumped whenever a new plan is asked for, so a late one is dropped.
    plan_generation: u64,
    running: Vec<AppProcess>,
    checking_running: bool,
    closing: bool,
    /// Asking nicely didn't close everything, so offer to force it.
    offer_force: bool,
    close_error: Option<String>,
    step: Step,
    ticked: HashSet<String>,
    find_error: Option<String>,
    /// Asked Windows once already, and Steam still had the game.
    steam_checked: bool,
    /// The program was confirmed gone in this flow.
    removed: bool,
    details_open: bool,
}

impl EventEmitter<FlowEvent> for UninstallFlow {}

impl UninstallFlow {
    pub fn new(app: InstalledApp, removal: Removal, cx: &mut Context<Self>) -> Self {
        let mut flow = Self {
            files_only: removal == Removal::FilesOnly,
            // Some programs register only a silent uninstaller.
            quiet: app.uninstall_support == "silent_only",
            app,
            removal,
            plan: Plan::NotNeeded,
            plan_generation: 0,
            running: Vec::new(),
            checking_running: false,
            closing: false,
            offer_force: false,
            close_error: None,
            step: Step::Review,
            ticked: HashSet::new(),
            find_error: None,
            steam_checked: false,
            removed: false,
            details_open: false,
        };
        // Keep the program's details: after it is gone, the leftover search
        // still needs to know where it lived.
        let state = core(cx);
        let id = flow.app.id.clone();
        runtime::run(
            cx,
            async move { commands::snapshot_app_identity(&state.state, id).await },
            |_, _, _| {},
        );
        flow.prepare(cx);
        if flow.removal != Removal::ListingOnly {
            flow.check_running(cx);
        }
        flow
    }

    pub fn open(flow: Entity<Self>, window: &mut Window, cx: &mut App) {
        window.open_sheet_at(Placement::Right, cx, move |base, _, _| {
            base.size(px(560.)).pb_4().resizable(false).child(flow.clone())
        });
    }

    /// Something is happening that a second uninstall would trip over.
    pub fn busy(&self) -> bool {
        matches!(self.step, Step::Removing | Step::Moving | Step::Finding) || self.closing
    }

    /// One line for the Apps page while the sheet is closed, or `None` when
    /// there is nothing worth coming back to.
    pub fn status_line(&self) -> Option<SharedString> {
        let name = &self.app.name;
        match &self.step {
            Step::Removing => Some(format!("Uninstalling {name}…").into()),
            Step::WaitingForSteam => Some(format!("Waiting for Steam to remove {name}").into()),
            Step::Finding => Some(format!("Looking for what {name} left behind…").into()),
            Step::Moving => Some(format!("Moving what {name} left behind…").into()),
            Step::Leftovers(report) if !report.candidates.is_empty() => Some(
                format!("{name} left some things behind").into(),
            ),
            Step::Result(outcome) if !outcome.removed => Some(outcome.title.clone().into()),
            _ => None,
        }
    }

    /* --------------------------------------------------------- preparing */

    fn prepare(&mut self, cx: &mut Context<Self>) {
        self.plan_generation += 1;
        let generation = self.plan_generation;
        let core = core(cx);
        let id = self.app.id.clone();
        let quiet = self.quiet;
        let route = self.removal;
        if self.files_only || matches!(route, Removal::Steam | Removal::Protected) {
            self.plan = Plan::NotNeeded;
            return;
        }
        self.plan = Plan::Preparing;
        runtime::run(
            cx,
            async move {
                let plan = match route {
                    Removal::Windows => commands::prepare_store_uninstall(&core.state, id)
                        .await
                        .map(Plan::Store),
                    Removal::ListingOnly => {
                        commands::prepare_broken_inventory_cleanup(&core.state, id)
                            .await
                            .map(Plan::Listing)
                    }
                    _ => commands::prepare_uninstall(&core.state, id, quiet)
                        .await
                        .map(Plan::Uninstaller),
                };
                plan.unwrap_or_else(Plan::Failed)
            },
            move |flow, plan, _| {
                if flow.plan_generation == generation {
                    flow.plan = plan;
                }
            },
        );
    }

    fn set_quiet(&mut self, quiet: bool, cx: &mut Context<Self>) {
        self.quiet = quiet;
        self.prepare(cx);
        cx.notify();
    }

    fn check_running(&mut self, cx: &mut Context<Self>) {
        self.checking_running = true;
        let core = core(cx);
        let id = self.app.id.clone();
        runtime::run(
            cx,
            async move { commands::discover_app_processes(&core.state, id).await },
            |flow, result, _| {
                flow.checking_running = false;
                match result {
                    Ok(found) => {
                        flow.running = found.into_iter().filter(|one| !one.is_critical).collect();
                        if flow.running.is_empty() {
                            flow.offer_force = false;
                            flow.close_error = None;
                        }
                    }
                    // Not knowing isn't a reason to stop: the uninstaller
                    // says so itself when the program is in the way.
                    Err(_) => flow.running.clear(),
                }
            },
        );
    }

    fn close_running(&mut self, force: bool, cx: &mut Context<Self>) {
        if self.closing || self.running.is_empty() {
            return;
        }
        self.closing = true;
        self.close_error = None;
        let core = core(cx);
        let id = self.app.id.clone();
        let pids: Vec<u32> = self.running.iter().take(64).map(|one| one.pid).collect();
        runtime::run(
            cx,
            async move { commands::terminate_app_processes(&core.state, id, pids, force).await },
            move |flow, result, cx| {
                flow.closing = false;
                match result {
                    Ok(results) => {
                        let stuck = results.iter().any(|one| !one.success);
                        flow.offer_force = stuck && !force;
                        if stuck && force {
                            flow.close_error = Some(
                                "Windows wouldn't close all of it. Restart your PC and try again."
                                    .into(),
                            );
                        }
                    }
                    Err(reason) => flow.close_error = Some(reason),
                }
                flow.check_running(cx);
            },
        );
        cx.notify();
    }

    /* ---------------------------------------------------------- removing */

    fn start(&mut self, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        if self.files_only {
            self.find_leftovers(cx);
            return;
        }
        if self.removal == Removal::Steam {
            match commands::open_steam_uninstall(self.app.id.clone()) {
                Ok(()) => self.step = Step::WaitingForSteam,
                Err(reason) => self.step = Step::Result(model::outcome("failed", &self.app.name, &reason)),
            }
            cx.notify();
            return;
        }
        let core = core(cx);
        let id = self.app.id.clone();
        match std::mem::replace(&mut self.plan, Plan::NotNeeded) {
            Plan::Uninstaller(plan) => {
                self.step = Step::Removing;
                runtime::run(
                    cx,
                    async move {
                        commands::execute_uninstall(core.host.clone(), &core.state, id, plan.plan_id, None)
                            .await
                            .map(|result| (result.status, result.message))
                    },
                    |flow, result, cx| flow.finish_removal(result, cx),
                );
            }
            Plan::Store(plan) => {
                self.step = Step::Removing;
                runtime::run(
                    cx,
                    async move {
                        commands::execute_store_uninstall(core.host.clone(), &core.state, plan.plan_id)
                            .await
                            .map(|result| (result.status, result.message))
                    },
                    |flow, result, cx| flow.finish_removal(result, cx),
                );
            }
            Plan::Listing(plan) => {
                self.step = Step::Moving;
                runtime::run(
                    cx,
                    async move {
                        commands::execute_broken_inventory_cleanup(
                            core.host.clone(),
                            &core.state,
                            plan.plan_id,
                            plan.registry_key_path,
                        )
                        .await
                    },
                    |flow, result, cx| flow.finish_listing(result, cx),
                );
            }
            other => self.plan = other,
        }
        cx.notify();
    }

    fn finish_removal(&mut self, result: Result<(String, String), String>, cx: &mut Context<Self>) {
        let outcome = match result {
            Ok((status, message)) => model::outcome(&status, &self.app.name, &message),
            Err(reason) => model::outcome("failed", &self.app.name, &reason),
        };
        self.removed = outcome.removed;
        let removed = outcome.removed;
        self.step = Step::Result(outcome);
        cx.emit(FlowEvent::InventoryChanged);
        if removed {
            self.find_leftovers(cx);
        }
    }

    fn finish_listing(&mut self, result: Result<LeftoverCleanReport, String>, cx: &mut Context<Self>) {
        self.step = match result {
            Ok(report) if report.errors.is_empty() => Step::Done {
                tone: Tone::Safe,
                title: "Entry cleared".into(),
                body: "Windows no longer lists it. Cyron kept a copy in Recently removed.".into(),
                problems: Vec::new(),
            },
            Ok(report) => Step::Done {
                tone: Tone::Caution,
                title: "The entry is still there".into(),
                body: "Windows wouldn't let Cyron clear it.".into(),
                problems: report.errors,
            },
            Err(reason) => Step::Done {
                tone: Tone::Danger,
                title: "Nothing was changed".into(),
                body: "Cyron couldn't clear this entry.".into(),
                problems: vec![reason],
            },
        };
        cx.emit(FlowEvent::InventoryChanged);
    }

    /// Steam works on its own time, so the user says when to look again.
    fn check_steam(&mut self, cx: &mut Context<Self>) {
        self.step = Step::Removing;
        let core = core(cx);
        let id = self.app.id.clone();
        runtime::run(
            cx,
            async move {
                commands::list_installed_apps(core.host.clone(), &core.state)
                    .await
                    .map(|inventory| inventory.apps.iter().any(|app| app.id == id))
            },
            |flow, listed, cx| match listed {
                Ok(false) => flow.finish_removal(Ok(("completed".into(), String::new())), cx),
                Ok(true) => {
                    flow.steam_checked = true;
                    flow.step = Step::WaitingForSteam;
                }
                Err(reason) => flow.finish_removal(Err(reason), cx),
            },
        );
        cx.notify();
    }

    /* --------------------------------------------------------- leftovers */

    /// Reads only. Nothing it finds is touched until the user says so.
    fn find_leftovers(&mut self, cx: &mut Context<Self>) {
        self.step = Step::Finding;
        self.find_error = None;
        let core = core(cx);
        let id = self.app.id.clone();
        let store = self.removal == Removal::Windows;
        runtime::run(
            cx,
            async move { commands::scan_app_leftovers(core.host.clone(), &core.state, id).await },
            move |flow, result, _| match result {
                Ok(mut report) => {
                    if store {
                        // Windows looks after a Store package's own settings.
                        report.candidates.retain(|one| one.kind != "registry_key");
                    }
                    flow.ticked = report
                        .candidates
                        .iter()
                        .filter(|one| one.selected && SafetyLevel::from_risk(&one.risk).ticked_by_default())
                        .map(|one| one.id.clone())
                        .collect();
                    flow.step = Step::Leftovers(report);
                }
                Err(reason) => {
                    flow.find_error = Some(reason);
                    flow.step = Step::Done {
                        tone: if flow.removed { Tone::Safe } else { Tone::Caution },
                        title: if flow.removed {
                            format!("{} is uninstalled", flow.app.name).into()
                        } else {
                            "Cyron couldn't look for its files".into()
                        },
                        body: "The search for leftovers didn't finish.".into(),
                        problems: flow.find_error.iter().cloned().collect(),
                    };
                }
            },
        );
        cx.notify();
    }

    fn toggle(&mut self, id: &str, on: bool, cx: &mut Context<Self>) {
        if on {
            self.ticked.insert(id.to_string());
        } else {
            self.ticked.remove(id);
        }
        cx.notify();
    }

    fn move_leftovers(&mut self, cx: &mut Context<Self>) {
        let Step::Leftovers(report) = &self.step else {
            return;
        };
        let ids: Vec<String> = report
            .candidates
            .iter()
            .filter(|one| {
                self.ticked.contains(&one.id) && SafetyLevel::from_risk(&one.risk).selectable()
            })
            .map(|one| one.id.clone())
            .collect();
        if ids.is_empty() {
            return;
        }
        let plan_id = report.plan_id.clone();
        let kept = report.candidates.len().saturating_sub(ids.len());
        self.step = Step::Moving;
        let core = core(cx);
        let id = self.app.id.clone();
        runtime::run(
            cx,
            async move {
                commands::clean_app_leftovers(core.host.clone(), &core.state, id, plan_id, ids).await
            },
            move |flow, result, cx| {
                flow.finish_leftovers(result, kept);
                cx.emit(FlowEvent::InventoryChanged);
            },
        );
        cx.notify();
    }

    fn finish_leftovers(&mut self, result: Result<LeftoverCleanReport, String>, kept: usize) {
        self.step = match result {
            Ok(report) => {
                let mut moved = Vec::new();
                if report.quarantined_files > 0 {
                    moved.push(format!(
                        "{} ({})",
                        format::files(report.quarantined_files),
                        format::bytes(report.quarantined_bytes)
                    ));
                }
                if report.deleted_registry_keys > 0 {
                    moved.push(format!(
                        "{} settings {}",
                        report.deleted_registry_keys,
                        if report.deleted_registry_keys == 1 { "entry" } else { "entries" }
                    ));
                }
                let clean = report.errors.is_empty();
                let body = if moved.is_empty() {
                    "Nothing was moved.".to_string()
                } else {
                    format!("Moved {} to Recently removed.", moved.join(" and "))
                };
                Step::Done {
                    tone: if clean { Tone::Safe } else { Tone::Caution },
                    title: if clean { "All cleaned up" } else { "Some things are still there" }.into(),
                    body: match kept {
                        0 => body.into(),
                        1 => format!("{body} You kept 1 other item.").into(),
                        _ => format!("{body} You kept {kept} other items.").into(),
                    },
                    problems: report.errors,
                }
            }
            Err(reason) => Step::Done {
                tone: Tone::Danger,
                title: "Nothing was moved".into(),
                body: "Cyron couldn't clean up what was left.".into(),
                problems: vec![reason],
            },
        };
    }

    /* ------------------------------------------------------------ pieces */

    fn needs_allow(&self, cx: &App) -> bool {
        commands::get_cleanup_mode(&core(cx).state)
    }

    /// Cleaning starts switched off each time Cyron opens. The step that
    /// needs it asks here instead of sending people to Settings.
    fn allow_card(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = *cx.palette();
        ui::card(cx)
            .bg(p.accent_soft)
            .flex()
            .flex_col()
            .gap_2()
            .child(strong("Allow Cyron to clean", cx))
            .child(
                div().text_size(px(13.)).text_color(p.text).child(
                    "Cyron starts with cleaning switched off, so nothing is removed by accident. \
                     Allow it to continue. It switches off again when Cyron closes.",
                ),
            )
            .child(
                div().pt_1().flex().child(
                    Button::new("flow-allow")
                        .label("Allow cleaning")
                        .primary()
                        .on_click(cx.listener(|_, _, _, cx| {
                            commands::set_cleanup_mode(&core(cx).state, false);
                            cx.notify();
                        })),
                ),
            )
    }

    fn title(&self) -> String {
        let name = &self.app.name;
        match &self.step {
            Step::Review if self.files_only => format!("Remove {name}?"),
            Step::Review if self.removal == Removal::ListingOnly => format!("Clear the entry for {name}?"),
            Step::Review => format!("Uninstall {name}?"),
            Step::Removing => format!("Uninstalling {name}"),
            Step::WaitingForSteam => "Finish in Steam".into(),
            Step::Result(outcome) => outcome.title.clone(),
            Step::Finding if self.removed => format!("{name} is uninstalled"),
            Step::Finding => format!("Looking for {name}"),
            Step::Leftovers(report) if report.candidates.is_empty() && self.removed => {
                format!("{name} is uninstalled")
            }
            Step::Leftovers(report) if report.candidates.is_empty() => "Nothing found".into(),
            Step::Leftovers(_) if self.removed => format!("{name} left some things behind"),
            Step::Leftovers(_) => format!("What Cyron found for {name}"),
            Step::Moving => "Moving to Recently removed".into(),
            Step::Done { title, .. } => title.to_string(),
        }
    }

    /// The icon beside the title once there is something to say.
    fn mark(&self) -> Option<(IconName, Tone)> {
        let tone = match &self.step {
            Step::Finding | Step::Leftovers(_) if self.removed => Tone::Safe,
            Step::Result(outcome) => super::uninstall_queue::tone_of(outcome.tone),
            Step::Done { tone, .. } => *tone,
            _ => return None,
        };
        Some((
            match tone {
                Tone::Safe => IconName::CircleCheck,
                Tone::Danger => IconName::CircleAlert,
                Tone::Caution => IconName::TriangleAlert,
                _ => IconName::Info,
            },
            tone,
        ))
    }

    fn explain(&self) -> &'static str {
        if self.files_only {
            return "Cyron looks for this app's files and settings itself. You see the list before anything moves.";
        }
        match self.removal {
            Removal::Windows => {
                "Windows removes it for your account. Then Cyron checks for anything left behind."
            }
            Removal::Steam => "Steam opens and asks you to confirm. Come back here when it's done.",
            Removal::ListingOnly => {
                "This app is already gone. Only its old entry in Windows' list is left. No files are touched, and Cyron keeps a copy of the entry."
            }
            Removal::Protected => "This is part of Windows, so Cyron leaves it alone.",
            _ => {
                "Cyron opens the app's own uninstaller, which may ask a question or two. Then Cyron checks for anything left behind."
            }
        }
    }

    fn running_card(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = *cx.palette();
        let mut names: Vec<String> = self
            .running
            .iter()
            .map(|one| {
                one.title
                    .clone()
                    .filter(|title| !title.is_empty())
                    .unwrap_or_else(|| one.name.clone())
            })
            .collect();
        names.sort();
        names.dedup();
        let more = names.len().saturating_sub(3);
        names.truncate(3);
        let mut list = names.join(", ");
        if more > 0 {
            list.push_str(&format!(" and {more} more"));
        }
        ui::card(cx)
            .bg(p.caution_soft)
            .flex()
            .flex_col()
            .gap_2()
            .child(strong(format!("{} is open", self.app.name), cx))
            .child(div().text_size(px(13.)).text_color(p.text).child(if self.offer_force {
                "It didn't close. It may be asking you to save something. Closing it now loses unsaved work."
            } else {
                "Save your work in it first. Closing it makes uninstalling go smoothly."
            }))
            .child(ui::muted(list, cx))
            .when_some(self.close_error.clone(), |this, error| {
                this.child(ui::inline_error(error, cx))
            })
            .child(
                div()
                    .pt_1()
                    .flex()
                    .gap_2()
                    .child(
                        Button::new("flow-close-app")
                            .label(if self.offer_force { "Close it anyway" } else { "Close it" })
                            .loading(self.closing || self.checking_running)
                            .on_click(cx.listener(|flow, _, _, cx| {
                                let force = flow.offer_force;
                                flow.close_running(force, cx)
                            })),
                    )
                    .when(self.offer_force, |this| {
                        this.child(
                            Button::new("flow-check-app")
                                .label("Check again")
                                .ghost()
                                .on_click(cx.listener(|flow, _, _, cx| {
                                    flow.offer_force = false;
                                    flow.check_running(cx);
                                    cx.notify();
                                })),
                        )
                    }),
            )
    }

    fn technical(&self, cx: &App) -> AnyElement {
        let mut rows = div().flex().flex_col();
        let mut row = |key: &'static str, value: String| {
            rows = std::mem::replace(&mut rows, div())
                .child(ui::key_value(key, ui::mono(value, cx), cx));
        };
        match &self.plan {
            Plan::Uninstaller(plan) => {
                let mut command = plan.executable.clone();
                for argument in &plan.arguments {
                    command.push(' ');
                    command.push_str(argument);
                }
                row("Runs", command);
            }
            Plan::Store(plan) => row("Package", plan.package_full_name.clone()),
            Plan::Listing(plan) => row("Entry", plan.registry_key_path.clone()),
            _ => {}
        }
        if let Some(location) = &self.app.install_location {
            row("Folder", location.clone());
        }
        row("Found in", self.app.hive.clone());
        rows.into_any_element()
    }

    fn review_step(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = *cx.palette();
        let entity = cx.entity();
        let can_choose_quiet = self.removal == Removal::Uninstaller
            && !self.files_only
            && self.app.quiet_uninstall_string.is_some()
            && self.app.uninstall_support != "silent_only";
        let needs_allow = self.removal == Removal::ListingOnly && self.needs_allow(cx);
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .text_size(metrics::TEXT_BODY)
                    .text_color(p.text)
                    .child(self.explain()),
            )
            .when(!self.running.is_empty(), |this| this.child(self.running_card(cx)))
            .when(needs_allow, |this| this.child(self.allow_card(cx)))
            .when(can_choose_quiet, |this| {
                this.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_4()
                        .child(
                            div()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .child(strong("Skip its questions", cx))
                                .child(ui::muted("The uninstaller works on its own with its usual choices.", cx)),
                        )
                        .child(
                            Switch::new("flow-quiet")
                                .checked(self.quiet)
                                .accessibility_label("Skip its questions")
                                .on_click(cx.listener(|flow, on: &bool, _, cx| flow.set_quiet(*on, cx))),
                        ),
                )
            })
            .when_some(
                match &self.plan {
                    Plan::Failed(reason) => Some(reason.clone()),
                    _ => None,
                },
                |this, reason| {
                    this.child(ui::banner(
                        Tone::Caution,
                        match self.removal {
                            Removal::ListingOnly => "Cyron can't clear this entry",
                            Removal::Windows => "Windows won't start removing it",
                            _ => "Its uninstaller can't be opened",
                        },
                        reason,
                        cx,
                    ))
                },
            )
            .child(components::details_disclosure(
                "flow-details",
                self.details_open,
                move |_, cx| {
                    entity.update(cx, |flow, cx| {
                        flow.details_open = !flow.details_open;
                        cx.notify();
                    })
                },
                || self.technical(cx),
                cx,
            ))
            .into_any_element()
    }

    fn leftover_row(&self, one: &LeftoverCandidate, cx: &mut Context<Self>) -> AnyElement {
        let id = one.id.clone();
        let entity = cx.entity();
        let place = model::leftover_place(&one.kind, &one.path);
        let kind = if one.kind == "directory" {
            format!("{place} · {}", format::files(one.file_count))
        } else {
            place.to_string()
        };
        let name = one.path.rsplit('\\').find(|part| !part.is_empty()).unwrap_or(&one.path);
        let path: SharedString = one.path.clone().into();
        components::check_row(
            SharedString::from(format!("left-{}", one.id)),
            SafetyLevel::from_risk(&one.risk),
            self.ticked.contains(&one.id),
            name.to_string(),
            Some(kind.into()),
            if one.kind == "registry_key" { String::new() } else { format::bytes(one.size) },
            move |on, _, cx| entity.update(cx, |flow, cx| flow.toggle(&id, on, cx)),
            cx,
        )
        .tooltip(move |window, cx| {
            gpui_kit::component::tooltip::Tooltip::new(path.clone()).build(window, cx)
        })
        .into_any_element()
    }

    fn leftovers_step(&self, report: &LeftoverScanReport, cx: &mut Context<Self>) -> AnyElement {
        let p = *cx.palette();
        if report.candidates.is_empty() {
            return div()
                .text_size(metrics::TEXT_BODY)
                .text_color(p.text)
                .child(if self.removed {
                    "Windows no longer lists it, and Cyron found nothing left behind."
                } else {
                    "Cyron found no files or settings that belong to this app."
                })
                .into_any_element();
        }
        let rows: Vec<AnyElement> =
            report.candidates.iter().map(|one| self.leftover_row(one, cx)).collect();
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .text_size(metrics::TEXT_BODY)
                    .text_color(p.text)
                    .child(
                        "Cyron ticked what is surely this app's. Look over the rest before you tick it.",
                    ),
            )
            .when(self.needs_allow(cx), |this| this.child(self.allow_card(cx)))
            .child(div().flex().flex_col().children(rows))
            .child(ui::banner(Tone::Safe, "You can undo this", REVIEW_REASSURANCE, cx))
            .into_any_element()
    }

    fn waiting(&self, text: impl Into<SharedString>, cx: &App) -> AnyElement {
        let p = *cx.palette();
        div()
            .flex()
            .items_center()
            .gap_3()
            .py_2()
            .child(Spinner::new().color(p.accent))
            .child(
                div()
                    .text_size(metrics::TEXT_BODY)
                    .text_color(p.text)
                    .child(text.into()),
            )
            .into_any_element()
    }

    fn body(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = *cx.palette();
        match &self.step {
            Step::Review => self.review_step(cx),
            Step::Removing => self.waiting(
                match self.removal {
                    Removal::Windows => "Windows is removing it…",
                    Removal::Steam => "Checking with Windows…",
                    _ if self.quiet => "Its uninstaller is working…",
                    _ => "Its uninstaller is open. Answer its questions in its own window.",
                },
                cx,
            ),
            Step::WaitingForSteam => div()
                .text_size(metrics::TEXT_BODY)
                .text_color(p.text)
                .child(if self.steam_checked {
                    "It's still installed. Choose Uninstall in the Steam window, wait for it to finish, then press Check again."
                } else {
                    "Choose Uninstall in the Steam window. When Steam is done, press Check again."
                })
                .into_any_element(),
            Step::Result(outcome) => plain(outcome.body.clone(), cx).into_any_element(),
            Step::Finding => self.waiting(
                if self.removed {
                    "Checking for anything left behind…"
                } else {
                    "Looking through your files and settings…"
                },
                cx,
            ),
            Step::Leftovers(report) => self.leftovers_step(report, cx),
            Step::Moving => self.waiting("Keep Cyron open. This is usually quick.", cx),
            Step::Done { body, problems, .. } => div()
                .flex()
                .flex_col()
                .gap_3()
                .child(plain(body.clone(), cx))
                .when(!problems.is_empty(), |this| {
                    this.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .children(problems.iter().take(6).map(|one| ui::muted(one.clone(), cx)))
                            .when(problems.len() > 6, |this| {
                                this.child(ui::muted(format!("And {} more.", problems.len() - 6), cx))
                            }),
                    )
                })
                .into_any_element(),
        }
    }

    fn footer(&self, cx: &mut Context<Self>) -> AnyElement {
        let close = |label: &'static str| {
            Button::new("flow-close")
                .label(label)
                .on_click(|_, window, cx| window.close_sheet(cx))
        };
        let row = div().flex().justify_end().gap_2();
        match &self.step {
            Step::Review => {
                let ready = match &self.plan {
                    Plan::NotNeeded => self.removal != Removal::Protected,
                    Plan::Uninstaller(_) | Plan::Store(_) => true,
                    Plan::Listing(_) => !self.needs_allow(cx),
                    Plan::Preparing | Plan::Failed(_) => false,
                };
                let label = if self.files_only {
                    "Find its files"
                } else {
                    match self.removal {
                        Removal::ListingOnly => "Clear entry",
                        Removal::Steam => "Open Steam",
                        _ => "Uninstall",
                    }
                };
                // When the uninstaller itself can't run, the way forward is
                // finding the files without it.
                let stuck = matches!(self.plan, Plan::Failed(_)) && self.removal == Removal::Uninstaller;
                row.child(close("Cancel"))
                    .child(if stuck {
                        self.files_button(cx).primary().into_any_element()
                    } else {
                        Button::new("flow-start")
                            .label(label)
                            .primary()
                            .loading(matches!(self.plan, Plan::Preparing))
                            .disabled(!ready || self.closing)
                            .on_click(cx.listener(|flow, _, _, cx| flow.start(cx)))
                            .into_any_element()
                    })
                    .into_any_element()
            }
            Step::Removing | Step::Finding | Step::Moving => {
                row.child(close("Hide")).into_any_element()
            }
            Step::WaitingForSteam => row
                .child(close("Close"))
                .child(
                    Button::new("flow-steam-check")
                        .label("Check again")
                        .primary()
                        .on_click(cx.listener(|flow, _, _, cx| flow.check_steam(cx))),
                )
                .into_any_element(),
            Step::Result(outcome) => row
                .when(outcome.offer_files && self.removal == Removal::Uninstaller, |this| {
                    this.child(self.files_button(cx))
                })
                .child(
                    Button::new("flow-retry")
                        .label("Try again")
                        .on_click(cx.listener(|flow, _, _, cx| {
                            flow.step = Step::Review;
                            flow.prepare(cx);
                            flow.check_running(cx);
                            cx.notify();
                        })),
                )
                .child(close("Done").primary())
                .into_any_element(),
            Step::Leftovers(report) if report.candidates.is_empty() => {
                row.child(close("Done").primary()).into_any_element()
            }
            Step::Leftovers(report) => {
                let bytes: u64 = report
                    .candidates
                    .iter()
                    .filter(|one| self.ticked.contains(&one.id))
                    .map(|one| one.size)
                    .sum();
                row.child(close(if self.removed { "Leave them" } else { "Cancel" }))
                    .child(
                        Button::new("flow-move")
                            .label(if bytes > 0 {
                                format!("Remove {}", format::bytes(bytes))
                            } else {
                                "Remove".to_string()
                            })
                            .primary()
                            .disabled(self.ticked.is_empty() || self.needs_allow(cx))
                            .on_click(cx.listener(|flow, _, _, cx| flow.move_leftovers(cx))),
                    )
                    .into_any_element()
            }
            Step::Done { .. } => row.child(close("Done").primary()).into_any_element(),
        }
    }

    fn files_button(&self, cx: &mut Context<Self>) -> Button {
        Button::new("flow-files")
            .label("Find its files instead")
            .on_click(cx.listener(|flow, _, _, cx| {
                flow.files_only = true;
                flow.plan_generation += 1;
                flow.plan = Plan::NotNeeded;
                flow.step = Step::Review;
                cx.notify();
            }))
    }
}

fn plain(text: impl Into<SharedString>, cx: &App) -> impl IntoElement {
    div()
        .text_size(metrics::TEXT_BODY)
        .text_color(cx.palette().text)
        .child(text.into())
}

fn strong(text: impl Into<SharedString>, cx: &App) -> impl IntoElement {
    div()
        .text_size(metrics::TEXT_BODY)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(cx.palette().text_strong)
        .child(text.into())
}

impl Render for UninstallFlow {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = *cx.palette();
        let mark = self.mark();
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
                    .when_some(mark, |this, (icon, tone)| {
                        this.child(Icon::new(icon).text_color(p.tone(tone).0))
                    })
                    .child(
                        div()
                            .min_w_0()
                            .text_size(px(20.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text_strong)
                            .child(self.title()),
                    ),
            )
            .child(
                div()
                    .id("flow-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(self.body(cx)),
            )
            .child(self.footer(cx))
    }
}
