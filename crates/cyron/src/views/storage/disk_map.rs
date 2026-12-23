//! Disk map: what fills a drive or folder, as a picture and as a list.

use std::collections::HashSet;
use std::ops::Range;
use std::path::Path;

use cyron_core::analyzer_actions::AnalyzerAction;
use cyron_core::commands;
use cyron_core::host::HostEvent;
use cyron_core::scan::{self, ScanNode, ScanOptions, ScanProgress, ScanResult};
use cyron_core::volumes::VolumeInfo;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::menu::{ContextMenuExt, DropdownMenu, PopupMenuItem};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Disableable, Icon, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    div, px, relative, AnyElement, App, ClipboardItem, Context, Div, FontWeight, InteractiveElement,
    IntoElement, ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Window,
};

use super::{back, places, remove, skips, Notice};
use crate::format;
use crate::runtime::{self, core};
use crate::storage_model::{self as model, plain};
use crate::theme::{metrics, PaletteExt, Tone};
use crate::ui;

/// The most tiles worth drawing: smaller ones are too thin to see or press.
const TILES: usize = 40;
/// Rows on screen at once in each list.
const ROWS: usize = 100;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Folders,
    Files,
    Types,
}

const TABS: [(Tab, &str); 3] =
    [(Tab::Folders, "Folders"), (Tab::Files, "Largest files"), (Tab::Types, "Kinds of files")];

/// How long ago a file changed, in days, for the largest files.
const AGES: [(u64, &str); 3] = [(0, "Any age"), (30, "Over a month old"), (365, "Over a year old")];

pub struct DiskMapView {
    drives: Vec<VolumeInfo>,
    /// The scan under way. A late result from an older one is dropped.
    job: Option<String>,
    progress: Option<ScanProgress>,
    result: Option<ScanResult>,
    trail: Vec<usize>,
    tab: Tab,
    notice: Option<Notice>,
    /// Which of [`AGES`], and which kind, the largest files are narrowed to.
    age: usize,
    kind: Option<(String, String)>,
    /// Locations ticked in the list on screen; `None` when not choosing.
    picked: Option<HashSet<String>>,
}

impl DiskMapView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        runtime::run(cx, async { commands::list_volumes() }, |view: &mut Self, drives, _| view.drives = drives);
        Self {
            drives: Vec::new(),
            job: None,
            progress: None,
            result: None,
            trail: Vec::new(),
            tab: Tab::Folders,
            notice: None,
            age: 0,
            kind: None,
            picked: None,
        }
    }

    pub fn scan(&mut self, path: String, cx: &mut Context<Self>) {
        self.stop(cx);
        let job = format!("map-{}", format::now_millis());
        self.job = Some(job.clone());
        self.progress = None;
        self.result = None;
        self.trail.clear();
        self.notice = None;
        self.kind = None;
        self.picked = None;
        let (include_hidden, exclusions) = skips(cx);
        let options = ScanOptions { include_hidden, exclusions, ..ScanOptions::default() };
        let core = core(cx);
        let id = job.clone();
        runtime::run(
            cx,
            async move { commands::start_scan(core.host.clone(), &core.state, id, path, options).await },
            move |view, result, _| {
                if view.job.as_ref() != Some(&job) {
                    return;
                }
                view.job = None;
                match result {
                    Ok(result) => {
                        if result.cancelled {
                            view.notice = Some((
                                Tone::Caution,
                                "You stopped early".into(),
                                "This shows only what Cyron had read by then.".into(),
                            ));
                        }
                        view.result = Some(result);
                    }
                    Err(reason) => {
                        view.notice = Some((Tone::Danger, "Cyron couldn't read that place".into(), reason.into()))
                    }
                }
            },
        );
        cx.notify();
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        if let Some(job) = &self.job {
            commands::cancel_scan(&core(cx).state, job.clone());
        }
    }

    pub fn on_host_event(&mut self, event: &HostEvent, cx: &mut Context<Self>) {
        if let Some(progress) = event.payload.downcast_ref::<ScanProgress>() {
            if self.job.as_deref() == Some(progress.job_id.as_str()) {
                self.progress = Some(progress.clone());
                cx.notify();
            }
        }
    }

    /// Saves the whole map, not only the folder on screen.
    fn save(&mut self, cx: &mut Context<Self>) {
        let home = std::env::var_os("USERPROFILE").map(std::path::PathBuf::from).unwrap_or_default();
        let picked = cx.prompt_for_new_path(&home, Some("Cyron disk map.csv"));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = picked.await else { return };
            let _ = this.update(cx, |view, cx| {
                let Some(result) = &view.result else { return };
                view.notice = Some(match scan::save(result, &path) {
                    Ok(()) => (Tone::Safe, "Disk map saved".into(), path.display().to_string().into()),
                    Err(reason) => (Tone::Danger, "The disk map wasn't saved".into(), reason.into()),
                });
                cx.notify();
            });
        })
        .detach();
    }

    fn pick(&mut self, path: &str, cx: &mut Context<Self>) {
        if let Some(picked) = &mut self.picked {
            if !picked.remove(path) {
                picked.insert(path.to_string());
            }
            cx.notify();
        }
    }

    /// "Select several", or what to do with the ticked rows.
    fn several(&self, cx: &mut Context<Self>) -> AnyElement {
        let bar = div().flex().flex_none().gap_2();
        let Some(picked) = &self.picked else {
            return bar
                .child(Button::new("map-several").label("Select several").small().on_click(cx.listener(|view, _, _, cx| {
                    view.picked = Some(HashSet::new());
                    view.notice = None;
                    cx.notify();
                })))
                .into_any_element();
        };
        let act = |id, label: String, action: AnalyzerAction| {
            Button::new(id).label(label).small().disabled(picked.is_empty()).on_click(cx.listener(
                move |view, _, window, cx| {
                    let paths = view.picked.iter().flatten().cloned().collect();
                    view.take(paths, action, window, cx)
                },
            ))
        };
        let label = if picked.is_empty() { "Move to the Recycle Bin".into() } else { format!("Move {} to the Recycle Bin", picked.len()) };
        bar.child(Button::new("map-cancel").label("Cancel").small().on_click(cx.listener(|view, _, _, cx| {
            view.picked = None;
            cx.notify();
        })))
        .child(act("map-delete", "Delete for good".into(), AnalyzerAction::Permanent).with_variant(ui::danger_quiet(cx)))
        .child(act("map-recycle", label, AnalyzerAction::Recycle).primary())
        .into_any_element()
    }

    fn take(&mut self, paths: Vec<String>, action: AnalyzerAction, window: &mut Window, cx: &mut Context<Self>) {
        remove(paths, action, window, cx, |view: &mut Self, notice, gone, cx| {
            view.notice = Some(notice);
            if !gone.is_empty() {
                view.picked = None;
            }
            // Taking out a file from another folder can move the ones on the
            // way to the folder that was open.
            if view.tab == Tab::Files {
                view.trail.clear();
            }
            if let Some(result) = &mut view.result {
                for path in &gone {
                    model::take_out(&mut result.root, path);
                    let inside = format!("{}\\", path.trim_end_matches('\\'));
                    result.largest_files.retain(|file| {
                        let file = plain(&file.path);
                        file != path && !file.starts_with(&inside)
                    });
                }
            }
            cx.notify();
        });
    }

    fn go(&mut self, index: usize, cx: &mut Context<Self>) {
        self.untick();
        self.trail.push(index);
        cx.notify();
    }

    /// Only what is ticked on screen is ever removed.
    fn untick(&mut self) {
        if let Some(picked) = &mut self.picked {
            picked.clear();
        }
    }

    fn row(
        &self,
        id: SharedString,
        node: (&str, &str, u64),
        whole: u64,
        opens: Option<usize>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = *cx.palette();
        let (name, path, size) = node;
        let share = if whole == 0 { 0.0 } else { size as f64 / whole as f64 };
        let folder = opens.is_some();
        let known = !path.is_empty();
        let (path, view) = (plain(path).to_string(), cx.entity());
        let trash = path.clone();
        let choosing = self.picked.is_some() && known;
        let tick = self.picked.as_ref().filter(|_| known).map(|picked| {
            let path = path.clone();
            Checkbox::new(SharedString::from(format!("tick-{id}")))
                .checked(picked.contains(&path))
                .accessibility_label(name.to_string())
                .on_click(cx.listener(move |view, _, _, cx| {
                    // The row behind it ticks too.
                    cx.stop_propagation();
                    view.pick(&path, cx)
                }))
        });
        div()
            .id(id.clone())
            .w_full()
            .min_h(metrics::ROW_TALL)
            .px_3()
            .flex()
            .items_center()
            .gap_3()
            .rounded(metrics::RADIUS)
            .hover(|style| style.bg(p.surface_hover))
            .children(tick)
            .child(Icon::new(if folder { IconName::Folder } else { IconName::File }).text_color(p.text_muted))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(ui::truncate(name.to_string()).text_size(metrics::TEXT_BODY).text_color(p.text_strong))
                    // The biggest files come from everywhere, so say where.
                    .when(self.tab == Tab::Files, |this| {
                        let folder = path.rsplit_once('\\').map_or("", |(folder, _)| folder).to_string();
                        this.child(ui::truncate(folder).text_size(px(12.)).text_color(p.text_muted))
                    }),
            )
            .child(div().w(px(120.)).flex_none().child(ui::meter(share, p.accent, cx)))
            .child(ui::muted(format::bytes(size), cx).w(px(76.)).flex_none().text_right())
            .child(div().w(px(32.)).flex_none().when(known && !choosing, |this| {
                this.child(
                    Button::new(SharedString::from(format!("trash-{id}")))
                        .icon(IconName::Trash)
                        .ghost()
                        .small()
                        .tooltip("Move to the Recycle Bin")
                        .accessibility_label("Move to the Recycle Bin")
                        .on_click(cx.listener(move |view, _, window, cx| {
                            cx.stop_propagation();
                            view.take(vec![trash.clone()], AnalyzerAction::Recycle, window, cx)
                        })),
                )
            }))
            .when(choosing, |this| {
                let path = path.clone();
                this.cursor_pointer().on_click(cx.listener(move |view, _, _, cx| view.pick(&path, cx)))
            })
            .when_some(opens.filter(|_| !choosing), |this, index| {
                this.cursor_pointer().on_click(cx.listener(move |view, _, _, cx| view.go(index, cx)))
            })
            .context_menu(move |menu, _, _| {
                if !known {
                    return menu;
                }
                let (shown, copied) = (path.clone(), path.clone());
                let (recycled, deleted) = ((view.clone(), path.clone()), (view.clone(), path.clone()));
                menu.item(PopupMenuItem::new("Show in File Explorer").on_click(move |_, _, _| {
                    let _ = commands::reveal_path(shown.clone());
                }))
                .item(PopupMenuItem::new("Copy its location").on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()))
                }))
                .separator()
                .item(PopupMenuItem::new("Move to the Recycle Bin").on_click(move |_, window, cx| {
                    let (view, path) = recycled.clone();
                    view.update(cx, |view, cx| view.take(vec![path], AnalyzerAction::Recycle, window, cx))
                }))
                .item(PopupMenuItem::new("Delete for good").on_click(move |_, window, cx| {
                    let (view, path) = deleted.clone();
                    view.update(cx, |view, cx| view.take(vec![path], AnalyzerAction::Permanent, window, cx))
                }))
            })
            .into_any_element()
    }

    /// The biggest things in this folder as tiles. Press a folder to go in.
    fn picture(&self, node: &ScanNode, order: &[usize], cx: &mut Context<Self>) -> AnyElement {
        let p = *cx.palette();
        let shown: Vec<usize> = order.iter().copied().take(TILES).collect();
        let sizes: Vec<u64> = shown.iter().map(|index| node.children[*index].size).collect();
        let tiles = model::tiles(&sizes, 960.0 / 300.0);
        div()
            .relative()
            .w_full()
            .h(px(300.))
            .rounded(metrics::RADIUS)
            .overflow_hidden()
            .children(shown.into_iter().zip(tiles).map(|(index, tile)| {
                let child = &node.children[index];
                let folder = child.kind == "dir";
                let roomy = tile.w > 0.07 && tile.h > 0.14;
                div()
                    .id(("tile", index))
                    .absolute()
                    .left(relative(tile.x as f32))
                    .top(relative(tile.y as f32))
                    .w(relative(tile.w as f32))
                    .h(relative(tile.h as f32))
                    .p(px(1.5))
                    .child(
                        div()
                            .size_full()
                            .overflow_hidden()
                            .rounded(metrics::RADIUS_XS)
                            .bg(if folder { p.accent.opacity(0.1 + 0.25 * (tile.w * tile.h) as f32) } else { p.fill })
                            .when(roomy, |this| {
                                this.p_2()
                                    .child(
                                        ui::truncate(child.name.clone())
                                            .text_size(px(12.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(p.text_strong),
                                    )
                                    .child(ui::muted(format::bytes(child.size), cx))
                            }),
                    )
                    .when(folder, |this| {
                        this.cursor_pointer()
                            .hover(|style| style.opacity(0.8))
                            .on_click(cx.listener(move |view, _, _, cx| view.go(index, cx)))
                    })
                    .tooltip({
                        let text: SharedString = format!("{}, {}", child.name, format::bytes(child.size)).into();
                        move |window, cx| gpui_kit::component::tooltip::Tooltip::new(text.clone()).build(window, cx)
                    })
            }))
            .into_any_element()
    }

    fn crumbs(&self, root: &ScanNode, cx: &mut Context<Self>) -> AnyElement {
        let p = *cx.palette();
        let steps: Range<usize> = 0..self.trail.len() + 1;
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1()
            .children(steps.map(|depth| {
                let node = model::at(root, &self.trail[..depth]);
                let here = depth == self.trail.len();
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .when(depth > 0, |this| {
                        this.child(Icon::new(IconName::ChevronRight).xsmall().text_color(p.text_faint))
                    })
                    .child(
                        div()
                            .id(("crumb", depth))
                            .text_size(px(13.))
                            .text_color(if here { p.text_strong } else { p.accent })
                            .when(!here, |this| {
                                this.cursor_pointer().on_click(cx.listener(move |view, _, _, cx| {
                                    view.trail.truncate(depth);
                                    view.untick();
                                    cx.notify();
                                }))
                            })
                            .child(plain(&node.name).to_string()),
                    )
            }))
            .into_any_element()
    }

    /// Which of the largest files to show.
    fn narrow(&self, result: &ScanResult, cx: &mut Context<Self>) -> AnyElement {
        let ages: Vec<SharedString> = AGES.iter().map(|(_, label)| (*label).into()).collect();
        let (view, menu_view) = (cx.entity(), cx.entity());
        let picked = self.kind.as_ref().map(|(key, _)| key.clone());
        let mut kinds = vec![(None, "Every kind".to_string())];
        let mut found: Vec<_> = result.categories.iter().filter(|one| one.bytes > 0).collect();
        found.sort_by_key(|one| std::cmp::Reverse(one.bytes));
        kinds.extend(found.iter().map(|one| (Some(one.key.clone()), one.label.clone())));
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .child(ui::segmented(
                "map-age",
                &ages,
                self.age,
                move |index, _, cx| {
                    view.update(cx, |view, cx| {
                        view.age = index;
                        view.untick();
                        cx.notify();
                    })
                },
                cx,
            ))
            .child(div().flex().gap_2().child(
                Button::new("map-kind")
                    .label(self.kind.as_ref().map_or("Every kind".into(), |(_, label)| label.clone()))
                    .small()
                    .dropdown_caret(true)
                    .dropdown_menu(move |menu, _, _| {
                        kinds.iter().cloned().fold(menu, |menu, (key, label)| {
                            let view = menu_view.clone();
                            menu.item(PopupMenuItem::new(label.clone()).checked(key == picked).on_click(
                                move |_, _, cx| {
                                    let kind = key.clone().map(|key| (key, label.clone()));
                                    view.update(cx, |view, cx| {
                                        view.kind = kind;
                                        view.untick();
                                        cx.notify();
                                    })
                                },
                            ))
                        })
                    }),
            )
            .child(self.several(cx)))
            .into_any_element()
    }

    fn finished(&self, result: &ScanResult, cx: &mut Context<Self>) -> AnyElement {
        let labels: Vec<SharedString> = TABS.iter().map(|(_, label)| (*label).into()).collect();
        let picked = TABS.iter().position(|(tab, _)| *tab == self.tab).unwrap_or(0);
        let view = cx.entity();
        let node = model::at(&result.root, &self.trail);
        let mut order: Vec<usize> = (0..node.children.len()).collect();
        order.sort_by_key(|index| std::cmp::Reverse(node.children[*index].size));
        let body = match self.tab {
            Tab::Folders => {
                let rows: Vec<_> = order
                    .iter()
                    .take(ROWS)
                    .map(|index| {
                        let child = &node.children[*index];
                        self.row(
                            SharedString::from(format!("node-{index}")),
                            (&child.name, &child.path, child.size),
                            node.size,
                            (child.kind == "dir").then_some(*index),
                            cx,
                        )
                    })
                    .collect();
                let empty = rows.is_empty();
                div()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(self.crumbs(&result.root, cx))
                            .when(!empty, |this| this.child(self.several(cx))),
                    )
                    .when(!empty, |this| this.child(self.picture(node, &order, cx)).child(list(rows, cx)))
                    .when(empty, |this| this.child(ui::muted("This folder is empty.", cx)))
            }
            Tab::Files => {
                let before = format::now_secs().saturating_sub(AGES[self.age].0 * 86_400);
                let root = Path::new(plain(&result.root_path));
                let files: Vec<_> = result
                    .largest_files
                    .iter()
                    .filter(|file| self.age == 0 || file.modified.is_some_and(|at| at < before))
                    .filter(|file| {
                        self.kind.as_ref().is_none_or(|(key, _)| {
                            cyron_core::storage::classify(root, Path::new(plain(&file.path)), false) == key
                        })
                    })
                    .collect();
                let most = files.first().map_or(0, |file| file.size);
                let rows: Vec<_> = files
                    .into_iter()
                    .take(ROWS)
                    .enumerate()
                    .map(|(index, file)| {
                        self.row(
                            SharedString::from(format!("file-{index}")),
                            (&file.name, &file.path, file.size),
                            most,
                            None,
                            cx,
                        )
                    })
                    .collect();
                let none = rows.is_empty();
                div()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(self.narrow(result, cx))
                    .child(if none {
                        ui::muted("None of the largest files are like that.", cx)
                    } else {
                        list(rows, cx)
                    })
            }
            Tab::Types => {
                let mut kinds: Vec<_> = result.categories.iter().filter(|one| one.bytes > 0).collect();
                kinds.sort_by_key(|one| std::cmp::Reverse(one.bytes));
                let rows = kinds
                    .iter()
                    .map(|one| {
                        let label = format!("{} · {}", one.label, format::files(one.file_count));
                        self.row(
                            SharedString::from(format!("kind-{}", one.key)),
                            (&label, "", one.bytes),
                            result.total_size,
                            None,
                            cx,
                        )
                    })
                    .collect();
                let mut endings: Vec<_> = result.extension_stats.iter().collect();
                endings.sort_by_key(|one| std::cmp::Reverse(one.size));
                let more = endings
                    .iter()
                    .take(20)
                    .map(|one| {
                        let ending = if one.extension.is_empty() { "No ending" } else { &one.extension };
                        let label = format!("{ending} · {}", format::files(one.file_count));
                        self.row(
                            SharedString::from(format!("ending-{}", one.extension)),
                            (&label, "", one.size),
                            result.total_size,
                            None,
                            cx,
                        )
                    })
                    .collect();
                div()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(list(rows, cx))
                    .child(ui::section_title("By file ending", cx))
                    .child(list(more, cx))
            }
        };
        let unread = result.errors.len();
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(ui::segmented(
                        "map-tabs",
                        &labels,
                        picked,
                        move |index, _, cx| {
                            view.update(cx, |view, cx| {
                                view.tab = TABS[index].0;
                                view.untick();
                                cx.notify();
                            })
                        },
                        cx,
                    ))
                    .child(ui::muted(
                        format!("{} in {}", format::bytes(result.root.size), format::files(result.root.file_count)),
                        cx,
                    )),
            )
            .child(body)
            .when(unread > 0, |this| {
                this.child(ui::muted(
                    format!("Windows wouldn't let Cyron read {unread} places, so they aren't counted."),
                    cx,
                ))
            })
            .into_any_element()
    }
}

fn list(rows: Vec<AnyElement>, cx: &App) -> Div {
    ui::card(cx).p_2().flex().flex_col().children(rows)
}

/// A scan under way, with a way to stop it.
pub(super) fn working<V: 'static>(
    title: &'static str,
    detail: String,
    stop: impl Fn(&mut V, &mut Context<V>) + 'static,
    cx: &mut Context<V>,
) -> AnyElement {
    let p = *cx.palette();
    ui::card(cx)
        .flex()
        .items_center()
        .gap_3()
        .child(Spinner::new().color(p.accent))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().text_size(metrics::TEXT_BODY).text_color(p.text_strong).child(title))
                .child(ui::truncate(detail).text_size(px(12.)).text_color(p.text_muted)),
        )
        .child(Button::new("scan-stop").label("Stop").on_click(cx.listener(move |view, _, _, cx| stop(view, cx))))
        .into_any_element()
}

impl Render for DiskMapView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let again = (self.result.is_some()).then(|| {
            div()
                .flex()
                .gap_2()
                .child(
                    Button::new("map-save")
                        .label("Save as a list")
                        .tooltip("Opens in Excel. End the name in .json to keep every detail.")
                        .on_click(cx.listener(|view, _, _, cx| view.save(cx))),
                )
                .child(Button::new("map-again").label("Look somewhere else").on_click(cx.listener(|view, _, _, cx| {
                    view.result = None;
                    view.notice = None;
                    cx.notify();
                })))
                .into_any_element()
        });
        let body = if self.job.is_some() {
            let detail = self.progress.as_ref().map_or_else(
                || "Starting…".to_string(),
                |now| format!("{}, {} so far. {}", format::files(now.files), format::bytes(now.bytes), plain(&now.current_dir)),
            );
            working("Reading how big everything is", detail, Self::stop, cx)
        } else if let Some(result) = self.result.take() {
            let body = self.finished(&result, cx);
            self.result = Some(result);
            body
        } else {
            places(&self.drives, Self::scan, cx)
        };
        ui::page(
            "disk-map-scroll",
            div()
                .child(back())
                .child(ui::page_header("Disk map", "See what takes up the most room.", again, cx))
                .when_some(self.notice.clone(), |this, (tone, title, body)| {
                    this.child(ui::banner(tone, title, body, cx))
                })
                .child(body),
        )
    }
}
