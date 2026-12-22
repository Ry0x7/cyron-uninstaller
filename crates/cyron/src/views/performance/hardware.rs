//! This PC: what's inside it, and how warm it is.

use cyron_core::commands;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{div, AnyElement, Context, Div, IntoElement, ParentElement, SharedString, Styled};

use super::{advanced, waiting, PerformanceView};
use crate::format;
use crate::runtime;
use crate::theme::Tone;
use crate::ui;

impl PerformanceView {
    pub(super) fn read_hardware(&mut self, cx: &mut Context<Self>) {
        self.hardware_error = None;
        runtime::run(cx, commands::read_hardware_profile(), |view, result, _| match result {
            Ok(profile) => view.hardware = Some(profile),
            Err(reason) => view.hardware_error = Some(reason.into()),
        });
    }

    pub(super) fn read_sensors(&mut self, cx: &mut Context<Self>) {
        runtime::run(cx, commands::read_thermal_sensors(), |view, result, _| match result {
            Ok(sensors) => {
                view.sensors = Some(sensors);
                view.sensors_error = None;
            }
            Err(reason) => view.sensors_error = Some(reason.into()),
        });
    }

    pub(super) fn hardware_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(profile) = &self.hardware else {
            return match &self.hardware_error {
                Some(reason) => ui::banner(Tone::Danger, "Cyron couldn't read this PC's parts", reason.clone(), cx)
                    .into_any_element(),
                None => waiting("Reading this PC's parts…", cx).into_any_element(),
            };
        };
        let expert = advanced(cx);
        let section = |title: &'static str, mut rows: Vec<(&'static str, String)>| -> Option<Div> {
            rows.retain(|(_, value)| !value.is_empty());
            (!rows.is_empty()).then(|| {
                ui::card(cx).child(ui::section_title(title, cx).pb_2()).children(
                    rows.into_iter().map(|(key, value)| ui::key_value(key, SharedString::from(value), cx)),
                )
            })
        };
        let join = |parts: [&Option<String>; 2]| {
            parts.into_iter().flatten().cloned().collect::<Vec<_>>().join(" ")
        };

        let cpu = &profile.cpu;
        let mut processor = vec![
            ("Name", cpu.name.clone()),
            ("Cores", format!("{} cores, {} threads", cpu.cores, cpu.logical_processors)),
            ("Speed", cpu.base_speed_mhz.map(format::clock).unwrap_or_default()),
        ];
        if expert {
            let cache = |size: u64| if size == 0 { String::new() } else { format::bytes(size) };
            processor.extend([
                ("Top speed", cpu.max_speed_mhz.map(format::clock).unwrap_or_default()),
                ("Maker", cpu.vendor.clone()),
                ("Family", format!("{} · model {} · stepping {}", cpu.family, cpu.model, cpu.stepping)),
                ("L1 cache", cache(cpu.l1_cache_bytes)),
                ("L2 cache", cache(cpu.l2_cache_bytes)),
                ("L3 cache", cache(cpu.l3_cache_bytes)),
                ("Virtual machines", if cpu.virtualization { "Supported" } else { "Not supported" }.into()),
                ("Hypervisor", if cpu.hypervisor_present { "Running" } else { "Not running" }.into()),
                ("Instructions", cpu.instructions.join(", ")),
            ]);
        }

        let memory = &profile.memory;
        let mut sticks = vec![("Total", memory.total_bytes.map(format::bytes).unwrap_or_default())];
        if memory.slots_total > 0 {
            sticks.push(("Slots", format!("{} of {} used", memory.modules.len(), memory.slots_total)));
        }
        for module in &memory.modules {
            let speed = module.configured_speed_mts.or(module.speed_mts);
            let mut parts = vec![format::bytes(module.size_bytes), module.kind.clone()];
            parts.extend(speed.map(|speed| format!("{speed} MT/s")));
            parts.extend(module.manufacturer.clone());
            if expert {
                parts.push(module.slot.clone());
                parts.extend(module.part_number.clone());
            }
            parts.retain(|part| !part.is_empty());
            sticks.push(("Stick", parts.join(" · ")));
        }

        let board = &profile.mainboard;
        let mainboard = vec![
            ("Board", join([&board.manufacturer, &board.product])),
            ("Version", board.version.clone().unwrap_or_default()),
            ("BIOS", join([&board.bios_vendor, &board.bios_version])),
            ("BIOS date", board.bios_date.clone().unwrap_or_default()),
        ];

        let sensors = self.sensors.as_ref();
        let warm: Vec<_> = sensors
            .iter()
            .flat_map(|snapshot| &snapshot.sensors)
            .filter_map(|one| Some((one, one.celsius.filter(|_| one.available)?)))
            .collect();
        let temperatures = ui::card(cx)
            .child(ui::section_title("Temperature", cx).pb_2())
            .children(warm.iter().map(|(one, celsius)| {
                ui::key_value(one.label.clone(), SharedString::from(if expert {
                    format!("{celsius:.0} °C · {}", one.source)
                } else {
                    format!("{celsius:.0} °C")
                }), cx)
            }))
            .when(warm.is_empty(), |this| {
                this.child(ui::muted(
                    match (&self.sensors_error, sensors) {
                        (Some(_), _) => "Cyron couldn't read the temperature.",
                        (_, Some(_)) => "This PC doesn't share its temperature with Windows.",
                        _ => "Reading…",
                    },
                    cx,
                ))
            });
        // Notes say what was read from where, which only matters to experts.
        let notes = profile.notes.iter().chain(sensors.iter().flat_map(|one| &one.notes));

        div()
            .flex()
            .flex_col()
            .gap_4()
            .children(section("Processor", processor))
            .children(section("Memory", sticks))
            .children(section("Mainboard", mainboard))
            .child(temperatures)
            .when(expert, |this| this.children(notes.map(|note| ui::muted(note.clone(), cx))))
            .into_any_element()
    }
}
