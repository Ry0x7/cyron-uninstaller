//! The deeper storage tools: disk map, duplicate finder, coding projects.
//! Each opens over Free up space and has a way back.

pub mod disk_map;
pub mod duplicates;
pub mod projects;

use std::collections::HashSet;

use cyron_core::analyzer_actions::{AnalyzerAction, AnalyzerActionReport};
use cyron_core::commands;
use cyron_core::volumes::VolumeInfo;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants};
use gpui_kit::component::{Sizable, WindowExt};
use gpui_kit::{
    div, px, AnyElement, App, Context, IntoElement, ParentElement, PathPromptOptions, SharedString,
    StatefulInteractiveElement, Styled, Window,
};

use crate::components::{icon_tile, plain_row};
use crate::format;
use crate::runtime::{self, core, Preferences};
use crate::shell::CloseStorageTool;
use crate::storage_model::plain;
use crate::theme::{PaletteExt, Tone};
use crate::ui;

type Notice = (Tone, SharedString, SharedString);

fn back() -> impl IntoElement {
    // The button's padding would push its label right of the page's edge.
    div().flex().ml(px(-10.)).child(
        Button::new("storage-back")
            .label("Free up space")
            .icon(IconName::ChevronLeft)
            .ghost()
            .small()
            .on_click(|_, window, cx| window.dispatch_action(Box::new(CloseStorageTool), cx)),
    )
}

/// What the disk tools skip, from Settings.
fn skips(cx: &App) -> (bool, Vec<String>) {
    let prefs = cx.global::<Preferences>();
    (!prefs.skip_hidden, prefs.excluded.clone())
}

/// Drives to pick from, and any folder.
fn places<V: 'static>(
    drives: &[VolumeInfo],
    pick: impl Fn(&mut V, String, &mut Context<V>) + Copy + 'static,
    cx: &mut Context<V>,
) -> AnyElement {
    let p = *cx.palette();
    let rows: Vec<_> = drives
        .iter()
        .map(|drive| {
            let mount = drive.mount.clone();
            let used = drive.total.saturating_sub(drive.free);
            let name = if drive.label.is_empty() {
                drive.mount.clone()
            } else {
                format!("{} ({})", drive.label, drive.mount.trim_end_matches('\\'))
            };
            plain_row(
                SharedString::from(format!("drive-{mount}")),
                Some(icon_tile(IconName::HardDrive, p.text_muted, p.fill).into_any_element()),
                name,
                Some(format!("{} used, {} free", format::bytes(used), format::bytes(drive.free)).into()),
                None,
                true,
                cx,
            )
            .on_click(cx.listener(move |view, _, _, cx| pick(view, mount.clone(), cx)))
        })
        .collect();
    let folder = plain_row(
        "choose-folder",
        Some(icon_tile(IconName::Folder, p.text_muted, p.fill).into_any_element()),
        "Choose a folder",
        Some("Faster than a whole drive.".into()),
        None,
        true,
        cx,
    )
    .on_click(cx.listener(move |_, _, _, cx| {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picked.await {
                if let Some(path) = paths.first() {
                    let path = path.to_string_lossy().into_owned();
                    let _ = this.update(cx, |view, cx| pick(view, path, cx));
                }
            }
        })
        .detach();
    }));
    ui::card(cx).p_2().flex().flex_col().children(rows).child(folder).into_any_element()
}

/// Asks, then moves items to the Recycle Bin or deletes them for good. The
/// backend measures the exact items first and only acts on that plan. `done`
/// gets the words to show and which of `paths` are gone.
fn remove<V: 'static>(
    paths: Vec<String>,
    action: AnalyzerAction,
    window: &mut Window,
    cx: &mut Context<V>,
    done: impl Fn(&mut V, Notice, Vec<String>, &mut Context<V>) + Clone + 'static,
) {
    let core = core(cx);
    let asked = paths.clone();
    cx.spawn_in(window, async move |this, cx| {
        let plan = {
            let core = core.clone();
            cx.background_executor()
                .spawn(async move { commands::prepare_analyzer_action(&core.state, paths, action).await })
                .await
        };
        let _ = this.update_in(cx, |view, window, cx| {
            let plan = match plan {
                Ok(plan) => plan,
                Err(reason) => {
                    let (notice, gone) = removal_result(Err(reason), &asked);
                    return done(view, notice, gone, cx);
                }
            };
            let recycle = action == AnalyzerAction::Recycle;
            let what = match plan.targets.as_slice() {
                [one] => format!("\u{201c}{}\u{201d}", name_of(&one.path)),
                many => format!("{} items", many.len()),
            };
            let mut note = format!("{}, {}.", format::files(plan.total_files), format::bytes(plan.total_bytes));
            note.push_str(if recycle {
                " You can still get this back from the Recycle Bin."
            } else {
                " You can't get this back afterwards."
            });
            for warning in plan.warnings.iter().take(3) {
                note.push_str(&format!("\n{warning}"));
            }
            let view = cx.entity();
            window.open_alert_dialog(cx, move |dialog, _, _| {
                let (view, done, asked) = (view.clone(), done.clone(), asked.clone());
                let plan_id = plan.plan_id.clone();
                dialog
                    .confirm()
                    .title(if recycle {
                        format!("Move {what} to the Recycle Bin?")
                    } else {
                        format!("Delete {what} for good?")
                    })
                    .description(note.clone())
                    .ok_text(if recycle { "Move" } else { "Delete for good" })
                    .ok_variant(if recycle { ButtonVariant::Primary } else { ButtonVariant::Danger })
                    .on_ok(move |_, _, cx| {
                        let (done, asked, plan_id) = (done.clone(), asked.clone(), plan_id.clone());
                        view.update(cx, |_, cx| {
                            let core = crate::runtime::core(cx);
                            runtime::run(
                                cx,
                                async move {
                                    commands::execute_analyzer_action(core.host.clone(), &core.state, plan_id).await
                                },
                                move |view, result, cx| {
                                    let (notice, gone) = removal_result(result, &asked);
                                    done(view, notice, gone, cx)
                                },
                            )
                        });
                        true
                    })
            });
        });
    })
    .detach();
}

fn removal_result(result: Result<AnalyzerActionReport, String>, asked: &[String]) -> (Notice, Vec<String>) {
    let report = match result {
        Ok(report) => report,
        Err(reason) => return ((Tone::Danger, "Nothing was removed".into(), reason.into()), Vec::new()),
    };
    // Deleting a folder reports every file in it.
    let done: HashSet<&str> = report
        .items
        .iter()
        .filter(|item| item.status == "completed")
        .map(|item| plain(&item.path))
        .collect();
    let gone = asked.iter().filter(|path| done.contains(plain(path).trim_end_matches('\\'))).cloned().collect();
    let failed = report.items.iter().find_map(|item| item.error.clone());
    let size = format::bytes(report.completed_bytes);
    let notice = match failed {
        Some(reason) if report.completed_bytes == 0 => {
            (Tone::Danger, "Nothing was removed".into(), reason.into())
        }
        Some(reason) => (Tone::Caution, format!("Removed {size}, but not everything").into(), reason.into()),
        None if report.operation == AnalyzerAction::Recycle => (
            Tone::Safe,
            format!("Moved {size} to the Recycle Bin").into(),
            "The space is free once you empty it.".into(),
        ),
        None => (Tone::Safe, format!("Freed {size}").into(), "Those files are gone for good.".into()),
    };
    (notice, gone)
}

pub fn name_of(path: &str) -> &str {
    path.trim_end_matches('\\').rsplit('\\').next().unwrap_or(path)
}
