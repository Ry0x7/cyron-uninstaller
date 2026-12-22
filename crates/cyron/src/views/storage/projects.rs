//! Coding projects: build output and downloads that a project can make again.
//! Source code is never listed. Removals go to Recently removed.

use std::collections::HashSet;

use cyron_core::commands;
use cyron_core::devscan::{DeveloperProject, DeveloperStorageScan};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::Disableable;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    div, AnyElement, App, Context, IntoElement, ParentElement, PathPromptOptions, Render,
    SharedString, Styled, Window,
};

use super::{back, Notice};
use crate::components::check_row;
use crate::format;
use crate::free_space_model::{run_copy, RunFacts, RunTone};
use crate::review_sheet::{self, ReviewItem};
use crate::runtime::{self, core, Preferences};
use crate::safety::SafetyLevel;
use crate::storage_model::plain;
use crate::theme::{PaletteExt, Tone};
use crate::ui;

pub struct ProjectsView {
    /// The one folder Explorer asked about, instead of the usual places.
    only: Option<String>,
    scan: Option<DeveloperStorageScan>,
    looking: bool,
    busy: bool,
    ticked: HashSet<String>,
    notice: Option<Notice>,
}

impl ProjectsView {
    pub fn new(only: Option<String>, cx: &mut Context<Self>) -> Self {
        let mut view =
            Self { only, scan: None, looking: false, busy: false, ticked: HashSet::new(), notice: None };
        view.look(cx);
        view
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        self.looking = true;
        let folders = match &self.only {
            Some(only) => vec![only.clone()],
            None => cx.global::<Preferences>().project_folders.clone(),
        };
        let folders = (!folders.is_empty()).then_some(folders);
        let core = core(cx);
        runtime::run(
            cx,
            async move { commands::scan_developer_storage(&core.state, folders, None).await },
            |view, result, _| {
                view.looking = false;
                match result {
                    Ok(mut scan) => {
                        let size = |one: &DeveloperProject| one.artifacts.iter().map(|part| part.size).sum::<u64>();
                        // The scan also finds projects in the usual places.
                        let only = view.only.as_ref().map(|only| plain(only).trim_end_matches('\\').to_lowercase());
                        scan.projects.retain(|project| {
                            !project.artifacts.is_empty()
                                && only.as_ref().is_none_or(|only| {
                                    let path = plain(&project.path).to_lowercase();
                                    path.strip_prefix(only).is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'))
                                })
                        });
                        scan.projects.sort_by_key(|project| std::cmp::Reverse(size(project)));
                        // Only what is safe and untouched for a while starts ticked.
                        view.ticked = scan
                            .projects
                            .iter()
                            .flat_map(|project| &project.artifacts)
                            .filter(|part| part.stale && SafetyLevel::from_risk(&part.risk).ticked_by_default())
                            .map(|part| part.id.clone())
                            .collect();
                        view.scan = Some(scan);
                    }
                    Err(reason) => {
                        view.notice =
                            Some((Tone::Danger, "Cyron couldn't look for projects".into(), reason.into()))
                    }
                }
            },
        );
        cx.notify();
    }

    fn add_folder(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Look here".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else { return };
            let _ = this.update(cx, |view, cx| {
                let core = core(cx);
                let prefs = cx.global_mut::<Preferences>();
                for path in paths {
                    let path = path.to_string_lossy().into_owned();
                    if !prefs.project_folders.contains(&path) {
                        prefs.project_folders.push(path);
                    }
                }
                prefs.clone().save(&core);
                view.only = None;
                view.look(cx);
            });
        })
        .detach();
    }

    fn review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(scan) = &self.scan else { return };
        let items: Vec<ReviewItem> = scan
            .projects
            .iter()
            .flat_map(|project| &project.artifacts)
            .filter(|part| self.ticked.contains(&part.id))
            .map(|part| ReviewItem {
                id: part.id.clone(),
                title: format!("{} in {}", part.label, part.project_name).into(),
                detail: Some(part.rebuild.clone().into()),
                size: part.size,
                level: SafetyLevel::from_risk(&part.risk),
            })
            .collect();
        let view = cx.entity().downgrade();
        review_sheet::review_chosen(
            "Clean up",
            items,
            move |ids: Vec<String>, _: &mut Window, cx: &mut App| {
                let _ = view.update(cx, |view, cx| view.clean(ids, cx));
            },
            window,
            cx,
        );
    }

    /// Measures exactly what was confirmed, then moves only that.
    fn clean(&mut self, ids: Vec<String>, cx: &mut Context<Self>) {
        let Some(scan_id) = self.scan.as_ref().map(|scan| scan.scan_id.clone()) else { return };
        self.busy = true;
        self.notice = None;
        let core = core(cx);
        runtime::run(
            cx,
            async move {
                let plan = commands::preview_developer_cleanup(&core.state, scan_id, ids.clone(), None).await?;
                commands::start_cleanup(core.host.clone(), &core.state, plan.plan_id, ids).await
            },
            |view, result, cx| {
                view.busy = false;
                view.notice = Some(match result {
                    Ok(report) => {
                        let (tone, title, body) = run_copy(RunFacts {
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
                        (tone, title.into(), body.into())
                    }
                    Err(reason) => (Tone::Danger, "Cleaning didn't start".into(), reason.into()),
                });
                view.look(cx);
            },
        );
        cx.notify();
    }

    fn project(&self, project: &DeveloperProject, cx: &mut Context<Self>) -> AnyElement {
        let rows: Vec<_> = project
            .artifacts
            .iter()
            .map(|part| {
                let (id, view) = (part.id.clone(), cx.entity());
                check_row(
                    SharedString::from(format!("part-{}", part.id)),
                    SafetyLevel::from_risk(&part.risk),
                    self.ticked.contains(&part.id),
                    part.label.clone(),
                    Some(part.rebuild.clone().into()),
                    format::bytes(part.size),
                    move |on, _, cx| {
                        view.update(cx, |view, cx| {
                            if on {
                                view.ticked.insert(id.clone());
                            } else {
                                view.ticked.remove(&id);
                            }
                            cx.notify();
                        })
                    },
                    cx,
                )
            })
            .collect();
        ui::card(cx)
            .p_4()
            .child(ui::section_title(project.name.clone(), cx))
            .child(ui::truncate(plain(&project.path).to_string()).text_size(gpui_kit::px(12.)).text_color(cx.palette().text_muted).pb_2())
            .children(rows)
            .into_any_element()
    }
}

impl Render for ProjectsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let add = Button::new("projects-add")
            .label("Add a folder")
            .on_click(cx.listener(|view, _, _, cx| view.add_folder(cx)))
            .into_any_element();
        let body = match &self.scan {
            _ if self.looking || self.busy => ui::card(cx)
                .flex()
                .items_center()
                .gap_3()
                .child(Spinner::new().color(cx.palette().accent))
                .child(if self.busy { "Moving files to Recently removed…" } else { "Looking for coding projects…" })
                .into_any_element(),
            Some(scan) if !scan.projects.is_empty() => {
                let chosen: u64 = scan
                    .projects
                    .iter()
                    .flat_map(|project| &project.artifacts)
                    .filter(|part| self.ticked.contains(&part.id))
                    .map(|part| part.size)
                    .sum();
                let projects: Vec<_> = scan.projects.iter().map(|project| self.project(project, cx)).collect();
                div()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(
                        ui::card(cx)
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .flex_1()
                                    .child(ui::section_title(
                                        if self.ticked.is_empty() {
                                            "Nothing picked yet".into()
                                        } else {
                                            format!("{} picked", format::bytes(chosen))
                                        },
                                        cx,
                                    ))
                                    .child(ui::muted("Your code is never listed. The project makes these again when you need them.", cx)),
                            )
                            .child(
                                Button::new("projects-review")
                                    .label("Review and clean")
                                    .primary()
                                    .disabled(self.ticked.is_empty())
                                    .on_click(cx.listener(|view, _, window, cx| view.review(window, cx))),
                            ),
                    )
                    .children(projects)
                    .into_any_element()
            }
            _ => ui::card(cx)
                .child(ui::empty_state(
                    IconName::CodeXml,
                    "Nothing to remove",
                    "If you keep your projects somewhere else, add that folder.",
                    None,
                    cx,
                ))
                .into_any_element(),
        };
        ui::page(
            "projects-scroll",
            div()
                .child(back())
                .child(ui::page_header(
                    "Project build files",
                    "What your coding projects can make again.",
                    Some(add),
                    cx,
                ))
                .when_some(self.notice.clone(), |this, (tone, title, body)| {
                    this.child(ui::banner(tone, title, body, cx))
                })
                .child(body),
        )
    }
}
