//! Read-only hardware inventory and thermal sensors for the Performance page.
//!
//! CPU identity comes from CPUID and the registry, the mainboard and BIOS from
//! the registry's `HARDWARE\DESCRIPTION` tree, and memory modules from the raw
//! SMBIOS table Windows exposes through `GetSystemFirmwareTable`. Temperature
//! is deliberately conservative: Windows offers no supported user-mode CPU die
//! sensor, so this module reads only the sources that exist on the machine
//! (ACPI thermal zones, an already-running LibreHardwareMonitor or
//! OpenHardwareMonitor, and the IOCTL temperature property of physical disks)
//! and reports a source plus an availability flag for every reading. Per-core
//! current clock comes from Windows' Processor Information counters (rated
//! frequency × % Processor Performance) through a one-shot PDH read with the
//! same availability rule. It never invents a number, installs a driver or
//! writes to the system.

use serde::Serialize;
use std::sync::{mpsc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use winreg::enums::HKEY_LOCAL_MACHINE;
use winreg::RegKey;

const PROFILE_TTL: Duration = Duration::from_secs(300);
const THERMAL_TTL: Duration = Duration::from_secs(10);
const CLOCK_SOURCE: &str = "Windows Processor Information counters";
const WMI_TIMEOUT: Duration = Duration::from_millis(3000);
const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x002D_1400;
const STORAGE_DEVICE_TEMPERATURE_PROPERTY: u32 = 12;
const MAX_PHYSICAL_DRIVES: u32 = 32;

/* ---------------------------------------------------------------- payload */

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CpuIdentity {
    pub name: String,
    pub vendor: String,
    pub family: u32,
    pub model: u32,
    pub stepping: u32,
    pub base_speed_mhz: Option<f64>,
    pub max_speed_mhz: Option<f64>,
    pub sockets: u32,
    pub cores: u32,
    pub logical_processors: u32,
    pub l1_cache_bytes: u64,
    pub l2_cache_bytes: u64,
    pub l3_cache_bytes: u64,
    pub instructions: Vec<String>,
    /// The processor advertises hardware virtualization support.
    pub virtualization: bool,
    pub hypervisor_present: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MainboardIdentity {
    pub manufacturer: Option<String>,
    pub product: Option<String>,
    pub version: Option<String>,
    pub bios_vendor: Option<String>,
    pub bios_version: Option<String>,
    pub bios_date: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryModule {
    pub slot: String,
    pub kind: String,
    pub size_bytes: u64,
    pub speed_mts: Option<u32>,
    pub configured_speed_mts: Option<u32>,
    pub manufacturer: Option<String>,
    pub part_number: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryInventory {
    pub total_bytes: Option<u64>,
    pub modules: Vec<MemoryModule>,
    pub slots_total: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HardwareProfile {
    pub captured_at: u64,
    pub cpu: CpuIdentity,
    pub mainboard: MainboardIdentity,
    pub memory: MemoryInventory,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThermalSensor {
    pub id: String,
    pub label: String,
    /// `cpu`, `storage` or `other`.
    pub kind: String,
    pub celsius: Option<f64>,
    pub source: String,
    pub available: bool,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CoreClock {
    pub index: u32,
    pub current_mhz: Option<u32>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CoreClocks {
    /// The Windows API that was asked, named even when it did not answer.
    pub source: String,
    /// True when at least one logical processor returned a plausible clock.
    pub available: bool,
    pub cores: Vec<CoreClock>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThermalSnapshot {
    pub captured_at: u64,
    pub sensors: Vec<ThermalSensor>,
    pub notes: Vec<String>,
    pub clocks: CoreClocks,
}

/* ------------------------------------------------------------ static cache */

static PROFILE: OnceLock<Mutex<Option<(Instant, HardwareProfile)>>> = OnceLock::new();
static THERMAL: OnceLock<Mutex<Option<(Instant, ThermalSnapshot)>>> = OnceLock::new();

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|value| value.as_millis() as u64)
        .unwrap_or(0)
}

/* ------------------------------------------------------------------- public */

/// CPU, mainboard and memory-module inventory. Static values are cached for
/// five minutes; `captured_at` is when the inventory was actually sampled, so
/// a cache hit keeps the original time instead of claiming a fresh read.
pub fn read_profile() -> HardwareProfile {
    let cache = PROFILE.get_or_init(|| Mutex::new(None));
    if let Ok(guard) = cache.lock() {
        if let Some((stored_at, profile)) = guard.as_ref() {
            if stored_at.elapsed() < PROFILE_TTL {
                return profile.clone();
            }
        }
    }

    let profile = build_profile();
    if let Ok(mut guard) = cache.lock() {
        *guard = Some((Instant::now(), profile.clone()));
    }
    profile
}

/// Best-effort temperatures from the sources Windows actually exposes. Cached
/// for ten seconds so a fast poll cannot repeatedly start WMI queries; a cache
/// hit keeps the original `captured_at` so the UI can show the reading's age.
pub fn read_thermal() -> ThermalSnapshot {
    let cache = THERMAL.get_or_init(|| Mutex::new(None));
    if let Ok(guard) = cache.lock() {
        if let Some((stored_at, snapshot)) = guard.as_ref() {
            if stored_at.elapsed() < THERMAL_TTL {
                return snapshot.clone();
            }
        }
    }

    let snapshot = build_thermal();
    if let Ok(mut guard) = cache.lock() {
        *guard = Some((Instant::now(), snapshot.clone()));
    }
    snapshot
}

/* ------------------------------------------------------------------ profile */

/// The registry name is usually the marketing name; CPUID's brand string is
/// the fallback when the firmware does not publish one.
fn preferred_cpu_name(registry_name: &str, brand: &str) -> String {
    if registry_name.trim().is_empty() {
        brand.trim().to_string()
    } else {
        registry_name.trim().to_string()
    }
}

fn build_profile() -> HardwareProfile {
    let static_info = crate::perf_live::read_hardware();
    let (vendor, brand, family, model, stepping, instructions, virtualization, hypervisor_present, max_speed_mhz) =
        read_cpuid();
    let mut notes = Vec::new();

    let name = preferred_cpu_name(&static_info.cpu_name, &brand);
    if name.trim().is_empty() {
        notes.push("The processor name is not published by this firmware.".into());
    }

    let memory = read_memory();
    if let Some(installed) = static_info.installed_memory_bytes {
        if memory.total_bytes.is_none() {
            notes.push(
                "SMBIOS did not publish memory-module detail; the installed total comes from Windows."
                    .into(),
            );
        }
        if memory
            .total_bytes
            .is_some_and(|total| total.saturating_add(256 * 1024 * 1024) < installed)
        {
            notes.push("Windows reports more installed memory than the SMBIOS modules describe.".into());
        }
    }

    HardwareProfile {
        captured_at: now_millis(),
        cpu: CpuIdentity {
            name,
            vendor: if vendor.is_empty() {
                "Unknown".to_string()
            } else {
                vendor
            },
            family,
            model,
            stepping,
            base_speed_mhz: static_info.base_speed_mhz,
            max_speed_mhz,
            sockets: static_info.sockets,
            cores: static_info.cores,
            logical_processors: static_info.logical_processors,
            l1_cache_bytes: static_info.l1_cache_bytes,
            l2_cache_bytes: static_info.l2_cache_bytes,
            l3_cache_bytes: static_info.l3_cache_bytes,
            instructions,
            virtualization,
            hypervisor_present,
        },
        mainboard: read_mainboard(),
        memory: MemoryInventory {
            total_bytes: memory
                .total_bytes
                .or(static_info.installed_memory_bytes)
                .filter(|total| *total > 0),
            ..memory
        },
        notes,
    }
}

/// CPUID leaf data. Returns vendor, brand, family/model/stepping, a stable
/// list of instruction-set names, whether the package advertises VT-x/SVM, and
/// the processor's own hypervisor bit. Values come from the CPU, not a guess.
#[allow(clippy::type_complexity)]
fn read_cpuid() -> (
    String,
    String,
    u32,
    u32,
    u32,
    Vec<String>,
    bool,
    bool,
    Option<f64>,
) {
    let leaf0 = core::arch::x86_64::__cpuid(0);
    let leaf1 = core::arch::x86_64::__cpuid(1);

    let mut vendor_bytes = Vec::with_capacity(12);
    vendor_bytes.extend_from_slice(&leaf0.ebx.to_le_bytes());
    vendor_bytes.extend_from_slice(&leaf0.edx.to_le_bytes());
    vendor_bytes.extend_from_slice(&leaf0.ecx.to_le_bytes());
    let vendor = String::from_utf8_lossy(&vendor_bytes)
        .trim_matches('\0')
        .trim()
        .to_string();

    let mut brand_bytes = Vec::with_capacity(48);
    if leaf0.eax >= 0x8000_0004 {
        for leaf in [0x8000_0002u32, 0x8000_0003, 0x8000_0004] {
            let value = core::arch::x86_64::__cpuid(leaf);
            for word in [value.eax, value.ebx, value.ecx, value.edx] {
                brand_bytes.extend_from_slice(&word.to_le_bytes());
            }
        }
    }
    let brand = String::from_utf8_lossy(&brand_bytes)
        .replace('\0', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");

    let stepping = leaf1.eax & 0xF;
    let base_model = (leaf1.eax >> 4) & 0xF;
    let base_family = (leaf1.eax >> 8) & 0xF;
    let ext_model = (leaf1.eax >> 16) & 0xF;
    let ext_family = (leaf1.eax >> 20) & 0xFF;
    let family = if base_family == 0xF {
        base_family + ext_family
    } else {
        base_family
    };
    let model = if base_family == 0x6 || base_family == 0xF {
        base_model + (ext_model << 4)
    } else {
        base_model
    };

    let ecx = leaf1.ecx;
    let edx = leaf1.edx;
    let leaf7 = if leaf0.eax >= 7 {
        core::arch::x86_64::__cpuid_count(7, 0)
    } else {
        core::arch::x86_64::CpuidResult {
            eax: 0,
            ebx: 0,
            ecx: 0,
            edx: 0,
        }
    };

    let mut instructions = Vec::new();
    let mut add = |present: bool, name: &str| {
        if present {
            instructions.push(name.to_string());
        }
    };
    add(edx & (1 << 25) != 0, "SSE");
    add(edx & (1 << 26) != 0, "SSE2");
    add(ecx & (1 << 0) != 0, "SSE3");
    add(ecx & (1 << 9) != 0, "SSSE3");
    add(ecx & (1 << 19) != 0, "SSE4.1");
    add(ecx & (1 << 20) != 0, "SSE4.2");
    add(ecx & (1 << 25) != 0, "AES");
    add(ecx & (1 << 12) != 0, "FMA3");
    add(ecx & (1 << 29) != 0, "F16C");
    add(ecx & (1 << 28) != 0, "AVX");
    add(ecx & (1 << 30) != 0, "RDRAND");
    add(leaf7.ebx & (1 << 3) != 0, "BMI1");
    add(leaf7.ebx & (1 << 8) != 0, "BMI2");
    add(leaf7.ebx & (1 << 5) != 0, "AVX2");
    add(leaf7.ebx & (1 << 29) != 0, "SHA");
    add(leaf7.ebx & (1 << 16) != 0, "AVX-512F");
    add(leaf7.ebx & (1 << 17) != 0, "AVX-512DQ");
    add(leaf7.ebx & (1 << 28) != 0, "AVX-512CD");
    add(leaf7.ebx & (1 << 30) != 0, "AVX-512BW");
    add(leaf7.ebx & (1 << 31) != 0, "AVX-512VL");

    let virtualization = ecx & (1 << 5) != 0 // VMX
        || ecx & (1 << 2) != 0; // SVM (AMD reports it in CPUID 0x80000001 ECX bit 2)
    let svm = if leaf0.eax >= 0x8000_0001 {
        core::arch::x86_64::__cpuid(0x8000_0001).ecx & (1 << 2) != 0
    } else {
        false
    };
    let hypervisor_present = ecx & (1 << 31) != 0;

    let max_speed_mhz = if leaf0.eax >= 0x16 {
        let leaf = core::arch::x86_64::__cpuid(0x16);
        let mhz = leaf.ebx & 0xFFFF;
        (mhz > 0).then_some(mhz as f64)
    } else {
        None
    };

    (
        vendor,
        brand,
        family,
        model,
        stepping,
        instructions,
        virtualization || svm,
        hypervisor_present,
        max_speed_mhz,
    )
}

fn read_mainboard() -> MainboardIdentity {
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let Ok(key) = hklm.open_subkey(r"HARDWARE\DESCRIPTION\System\BIOS") else {
        return MainboardIdentity::default();
    };
    let read = |name: &str| -> Option<String> {
        key.get_value::<String, _>(name)
            .ok()
            .map(|value| value.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|value| !value.is_empty())
    };
    MainboardIdentity {
        manufacturer: read("BaseBoardManufacturer"),
        product: read("BaseBoardProduct"),
        version: read("BaseBoardVersion"),
        bios_vendor: read("BIOSVendor"),
        bios_version: read("BIOSVersion"),
        bios_date: read("BIOSReleaseDate"),
    }
}

fn read_memory() -> MemoryInventory {
    match raw_smbios() {
        Some(raw) => parse_smbios_memory(&raw),
        None => MemoryInventory::default(),
    }
}

fn raw_smbios() -> Option<Vec<u8>> {
    use windows_sys::Win32::System::SystemInformation::GetSystemFirmwareTable;
    // 'RSMB' is the provider signature for the raw SMBIOS table.
    const RSMB: u32 = 0x5253_4D42;
    let size = unsafe { GetSystemFirmwareTable(RSMB, 0, std::ptr::null_mut(), 0) };
    if size < 8 {
        return None;
    }
    let mut buffer = vec![0u8; size as usize];
    let written = unsafe {
        GetSystemFirmwareTable(RSMB, 0, buffer.as_mut_ptr() as *mut _, buffer.len() as u32)
    };
    if written < 8 || written > buffer.len() as u32 {
        return None;
    }
    buffer.truncate(written as usize);
    Some(buffer)
}

/// Parses raw SMBIOS structures for Type 17 (Memory Device) records. The
/// parser is pure so the format can be tested against fixtures without
/// touching the machine's firmware.
fn parse_smbios_memory(raw: &[u8]) -> MemoryInventory {
    // The raw table starts with an 8-byte header: calling method, major,
    // minor, DMI revision and the table length.
    let mut offset = 8usize;
    let mut modules = Vec::new();
    let mut slots_total = 0usize;

    while offset + 4 <= raw.len() {
        let structure_type = raw[offset];
        let length = raw[offset + 1] as usize;
        if length < 4 || offset + length > raw.len() {
            break;
        }

        // Strings follow the formatted area and end with a double NUL.
        let mut strings = Vec::new();
        let mut cursor = offset + length;
        if cursor + 1 < raw.len() {
            if raw[cursor] == 0 && raw[cursor + 1] == 0 {
                cursor += 2;
            } else {
                loop {
                    let start = cursor;
                    while cursor < raw.len() && raw[cursor] != 0 {
                        cursor += 1;
                    }
                    strings.push(String::from_utf8_lossy(&raw[start..cursor]).to_string());
                    if cursor + 1 >= raw.len() {
                        cursor = raw.len();
                        break;
                    }
                    cursor += 1;
                    if raw[cursor] == 0 {
                        cursor += 1;
                        break;
                    }
                }
            }
        }

        if structure_type == 17 && length >= 0x15 {
            slots_total += 1;
            let field_u16 = |position: usize| -> u16 {
                if position + 2 <= length {
                    u16::from_le_bytes([raw[offset + position], raw[offset + position + 1]])
                } else {
                    0
                }
            };
            let field_u8 = |position: usize| -> u8 {
                if position < length {
                    raw[offset + position]
                } else {
                    0
                }
            };
            let field_u32 = |position: usize| -> u32 {
                if position + 4 <= length {
                    u32::from_le_bytes([
                        raw[offset + position],
                        raw[offset + position + 1],
                        raw[offset + position + 2],
                        raw[offset + position + 3],
                    ])
                } else {
                    0
                }
            };
            let string_at = |index: u8| -> Option<String> {
                if index == 0 {
                    return None;
                }
                strings
                    .get(index as usize - 1)
                    .map(|value| value.trim().to_string())
                    .filter(|value| !value.is_empty())
            };

            let size_raw = field_u16(0x0C);
            let size_bytes = if size_raw == 0x7FFF {
                u64::from(field_u32(0x1C) & 0x7FFF_FFFF) * 1024 * 1024
            } else if size_raw == 0xFFFF || size_raw == 0 {
                0
            } else if size_raw & 0x8000 != 0 {
                u64::from(size_raw & 0x7FFF) * 1024
            } else {
                u64::from(size_raw) * 1024 * 1024
            };

            if size_bytes > 0 {
                let speed = field_u16(0x15);
                let configured = if length >= 0x22 { field_u16(0x20) } else { 0 };
                modules.push(MemoryModule {
                    slot: string_at(field_u8(0x10))
                        .or_else(|| string_at(field_u8(0x11)))
                        .unwrap_or_else(|| format!("Slot {}", modules.len() + 1)),
                    kind: memory_type_name(field_u8(0x12)).to_string(),
                    size_bytes,
                    speed_mts: (speed > 0 && speed != 0xFFFF).then_some(u32::from(speed)),
                    configured_speed_mts: (configured > 0 && configured != 0xFFFF)
                        .then_some(u32::from(configured)),
                    manufacturer: string_at(field_u8(0x17)),
                    part_number: string_at(field_u8(0x1A)),
                });
            }
        }

        if structure_type == 127 {
            break;
        }
        offset = cursor;
    }

    let total_bytes = modules
        .iter()
        .map(|module| module.size_bytes)
        .reduce(|left, right| left.saturating_add(right));

    MemoryInventory {
        total_bytes,
        modules,
        slots_total,
    }
}

fn memory_type_name(code: u8) -> &'static str {
    match code {
        0x12 => "DDR",
        0x13 => "DDR2",
        0x18 => "DDR3",
        0x1A => "DDR4",
        0x1D => "DDR5",
        0x1B => "LPDDR4",
        0x1C => "LPDDR4X",
        0x1E => "LPDDR5",
        0x1F => "HBM3",
        _ => "Unknown",
    }
}

/* ----------------------------------------------------------------- thermal */

fn read_core_clocks() -> CoreClocks {
    match crate::perf_live::read_processor_clocks() {
        Ok(readings) => clocks_from_readings(
            readings,
            std::thread::available_parallelism()
                .map(|count| count.get())
                .unwrap_or(0),
        ),
        Err(error) => CoreClocks {
            source: CLOCK_SOURCE.into(),
            available: false,
            cores: Vec::new(),
            note: Some(format!(
                "{CLOCK_SOURCE} did not answer ({error}). No per-core frequency is shown."
            )),
        },
    }
}

fn clocks_from_readings(readings: Vec<(u32, u32)>, expected: usize) -> CoreClocks {
    let highest = readings
        .iter()
        .map(|(index, _)| *index as usize + 1)
        .max()
        .unwrap_or(0);
    let count = expected.max(highest);
    let mut values: Vec<Option<u32>> = vec![None; count];
    for (index, mhz) in readings {
        // read_processor_clocks already filters this; keep the guard so a bad
        // reading can never turn into a displayed frequency.
        if (100..=20_000).contains(&mhz) {
            if let Some(slot) = values.get_mut(index as usize) {
                *slot = Some(mhz);
            }
        }
    }
    let cores: Vec<CoreClock> = values
        .into_iter()
        .enumerate()
        .map(|(index, current_mhz)| CoreClock {
            index: index as u32,
            current_mhz,
        })
        .collect();
    let reported = cores
        .iter()
        .filter(|core| core.current_mhz.is_some())
        .count();
    let available = reported > 0;
    let note = if cores.is_empty() {
        Some("Windows returned no processor counter record. No frequency is shown.".into())
    } else if !available {
        Some(
            "Windows reported no plausible current clock for any logical processor. No frequency is shown."
                .into(),
        )
    } else if reported < cores.len() {
        Some(format!(
            "{reported} of {} logical processors reported a current clock; the rest are left blank.",
            cores.len()
        ))
    } else {
        None
    };

    CoreClocks {
        source: CLOCK_SOURCE.into(),
        available,
        cores,
        note,
    }
}

fn build_thermal() -> ThermalSnapshot {
    let clocks = read_core_clocks();
    let mut sensors: Vec<ThermalSensor> = Vec::new();
    let mut notes: Vec<String> = Vec::new();

    match wmi_acpi_thermal() {
        Ok(rows) => {
            for (index, (instance, tenths_kelvin)) in rows.into_iter().enumerate() {
                let celsius = kelvin_tenths_to_celsius(tenths_kelvin);
                let label = if instance.trim().is_empty() {
                    format!("ACPI thermal zone {}", index + 1)
                } else {
                    instance
                };
                sensors.push(ThermalSensor {
                    id: format!("acpi:{index}"),
                    label,
                    kind: "other".into(),
                    celsius,
                    source: "ACPI thermal zone".into(),
                    available: celsius.is_some(),
                    detail: if celsius.is_some() {
                        Some("Firmware thermal zone; not necessarily the CPU die.".into())
                    } else {
                        Some("The firmware returned a value outside a plausible range.".into())
                    },
                });
            }
        }
        Err(error) => notes.push(format!("ACPI thermal zones: {error}")),
    }

    for (source, namespace) in [
        ("LibreHardwareMonitor", "ROOT\\LibreHardwareMonitor"),
        ("OpenHardwareMonitor", "ROOT\\OpenHardwareMonitor"),
    ] {
        match wmi_monitor_temperatures(namespace) {
            Ok(rows) => {
                for (index, (name, value)) in rows.into_iter().enumerate() {
                    let celsius = plausible_celsius(value);
                    let kind = if name.to_ascii_lowercase().contains("cpu")
                        || name.to_ascii_lowercase().contains("core")
                        || name.to_ascii_lowercase().contains("package")
                    {
                        "cpu"
                    } else {
                        "other"
                    };
                    sensors.push(ThermalSensor {
                        id: format!("{source}:{index}"),
                        label: name,
                        kind: kind.into(),
                        celsius,
                        source: source.into(),
                        available: celsius.is_some(),
                        detail: Some(format!(
                            "Read from the running {source} sensor service; Cyron installed nothing."
                        )),
                    });
                }
            }
            Err(error) if error.contains("Invalid namespace") || error.contains("0x8004100E") => {}
            Err(error) => notes.push(format!("{source}: {error}")),
        }
    }

    sensors.extend(storage_temperatures());

    if !sensors.iter().any(|sensor| sensor.available) {
        notes.push(
            "No temperature source answered. Windows exposes no supported user-mode CPU die sensor and Cyron does not install a kernel driver."
                .into(),
        );
    } else if !sensors.iter().any(|sensor| sensor.kind == "cpu" && sensor.available) {
        notes.push(
            "CPU die temperature needs a sensor service or firmware thermal zone; Cyron reports the sensors above and leaves CPU temperature unclaimed."
                .into(),
        );
    }

    ThermalSnapshot {
        captured_at: now_millis(),
        sensors,
        notes,
        clocks,
    }
}

fn kelvin_tenths_to_celsius(tenths: u32) -> Option<f64> {
    if tenths == 0 {
        return None;
    }
    plausible_celsius(tenths as f64 / 10.0 - 273.15)
}

fn plausible_celsius(value: f64) -> Option<f64> {
    if value.is_finite() && value > -20.0 && value < 130.0 {
        Some((value * 10.0).round() / 10.0)
    } else {
        None
    }
}

/// Runs one WMI query off this thread so a stalled provider cannot wedge the
/// sampler. A timed-out worker is abandoned; the cache prevents new ones from
/// piling up on every poll.
fn bounded<T: Send + 'static>(
    label: &'static str,
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let (sender, receiver) = mpsc::channel();
    std::thread::Builder::new()
        .name(format!("cyron-{label}"))
        .spawn(move || {
            let _ = sender.send(work());
        })
        .map_err(|error| format!("could not start the {label} query: {error}"))?;
    match receiver.recv_timeout(WMI_TIMEOUT) {
        Ok(result) => result,
        Err(_) => Err(format!("{label} did not answer within 3 seconds")),
    }
}

fn wmi_acpi_thermal() -> Result<Vec<(String, u32)>, String> {
    bounded("ACPI thermal zone", || {
        let rows = wmi::query(
            "ROOT\\WMI",
            "SELECT InstanceName, CurrentTemperature FROM MSAcpi_ThermalZoneTemperature",
            &["InstanceName", "CurrentTemperature"],
        )?;
        Ok(rows
            .into_iter()
            .filter_map(|row| {
                let instance = row.string("InstanceName").unwrap_or_default();
                let value = row.number("CurrentTemperature")?;
                (value > 0.0).then_some((instance, value as u32))
            })
            .collect())
    })
}

fn wmi_monitor_temperatures(namespace: &str) -> Result<Vec<(String, f64)>, String> {
    let namespace = namespace.to_string();
    bounded("hardware monitor", move || {
        let rows = wmi::query(
            &namespace,
            "SELECT Name, SensorType, Value FROM Sensor",
            &["Name", "SensorType", "Value"],
        )?;
        Ok(rows
            .into_iter()
            .filter(|row| {
                row.string("SensorType")
                    .is_some_and(|kind| kind.eq_ignore_ascii_case("temperature"))
            })
            .filter_map(|row| Some((row.string("Name")?, row.number("Value")?)))
            .collect())
    })
}

/* -------------------------------------------------------- storage sensors */

#[repr(C)]
#[derive(Clone, Copy)]
struct StoragePropertyQuery {
    property_id: u32,
    query_type: u32,
    additional: [u8; 1],
}

fn storage_temperatures() -> Vec<ThermalSensor> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows_sys::Win32::System::IO::DeviceIoControl;

    const GENERIC_READ: u32 = 0x8000_0000;
    const INVALID_HANDLE: isize = -1;
    let mut sensors = Vec::new();

    for index in 0..MAX_PHYSICAL_DRIVES {
        let path: Vec<u16> = format!("\\\\.\\PhysicalDrive{index}")
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();

        let mut handle = unsafe {
            CreateFileW(
                path.as_ptr(),
                GENERIC_READ,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                std::ptr::null_mut(),
            )
        };
        if handle as isize == INVALID_HANDLE {
            handle = unsafe {
                CreateFileW(
                    path.as_ptr(),
                    0,
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                    std::ptr::null(),
                    OPEN_EXISTING,
                    0,
                    std::ptr::null_mut(),
                )
            };
        }
        if handle as isize == INVALID_HANDLE || handle.is_null() {
            continue;
        }

        let query = StoragePropertyQuery {
            property_id: STORAGE_DEVICE_TEMPERATURE_PROPERTY,
            query_type: 0,
            additional: [0],
        };
        let mut output = [0u8; 1024];
        let mut returned = 0u32;
        let ok = unsafe {
            DeviceIoControl(
                handle,
                IOCTL_STORAGE_QUERY_PROPERTY,
                &query as *const StoragePropertyQuery as *const _,
                std::mem::size_of::<StoragePropertyQuery>() as u32,
                output.as_mut_ptr() as *mut _,
                output.len() as u32,
                &mut returned,
                std::ptr::null_mut(),
            )
        };
        unsafe { CloseHandle(handle) };

        if ok == 0 || returned < 16 {
            continue;
        }
        let count = u16::from_le_bytes([output[12], output[13]]) as usize;
        for entry in 0..count.min(8) {
            let base = 16 + entry * 16;
            if base + 4 > output.len() {
                break;
            }
            let temperature = i16::from_le_bytes([output[base + 2], output[base + 3]]);
            let celsius = plausible_celsius(f64::from(temperature));
            sensors.push(ThermalSensor {
                id: format!("storage:{index}:{entry}"),
                label: format!("Physical drive {index}"),
                kind: "storage".into(),
                celsius,
                source: "Storage IOCTL".into(),
                available: celsius.is_some(),
                detail: Some(
                    "Reported by the drive's own SMART temperature property; no driver required."
                        .into(),
                ),
            });
        }
    }
    sensors
}

/* --------------------------------------------------------------------- WMI */

mod wmi {
    use std::collections::HashMap;

    /// One row with only the requested properties, already coerced to a
    /// string and/or a number. WMI variants are converted through the
    /// windows-rs `TryFrom<&VARIANT>` implementations.
    pub struct Row {
        values: HashMap<String, Value>,
    }

    enum Value {
        Text(String),
        Number(f64),
        Other,
    }

    impl Row {
        pub fn string(&self, key: &str) -> Option<String> {
            match self.values.get(key) {
                Some(Value::Text(value)) => Some(value.clone()),
                _ => None,
            }
        }

        pub fn number(&self, key: &str) -> Option<f64> {
            match self.values.get(key) {
                Some(Value::Number(value)) => Some(*value),
                Some(Value::Text(value)) => value.parse().ok(),
                _ => None,
            }
        }

        #[allow(dead_code)]
        pub fn is_empty(&self) -> bool {
            self.values.is_empty()
        }
    }

    pub fn query(namespace: &str, query: &str, properties: &[&str]) -> Result<Vec<Row>, String> {
        use windows::core::BSTR;
        use windows::Win32::Foundation::RPC_E_TOO_LATE;
        use windows::Win32::System::Com::{
            CoCreateInstance, CoInitializeEx, CoInitializeSecurity, CoUninitialize,
            CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, EOAC_NONE,
            RPC_C_AUTHN_LEVEL_DEFAULT, RPC_C_IMP_LEVEL_IMPERSONATE,
        };
        use windows::Win32::System::Variant::VARIANT;
        use windows::Win32::System::Wmi::{
            IWbemClassObject, IWbemContext, IWbemLocator, WbemContext, WbemLocator,
            WBEM_FLAG_FORWARD_ONLY, WBEM_FLAG_RETURN_IMMEDIATELY, WBEM_INFINITE,
        };

        unsafe {
            let initialized = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            if initialized {
                // WMI requires a process security policy. A host that already
                // set one keeps it (RPC_E_TOO_LATE); this is not an error.
                let security = CoInitializeSecurity(
                    None,
                    -1,
                    None,
                    None,
                    RPC_C_AUTHN_LEVEL_DEFAULT,
                    RPC_C_IMP_LEVEL_IMPERSONATE,
                    None,
                    EOAC_NONE,
                    None,
                );
                if let Err(error) = &security {
                    if error.code() != RPC_E_TOO_LATE {
                        let _ = error;
                    }
                }
            }
            let result = (|| -> windows::core::Result<Vec<Row>> {
                let locator: IWbemLocator =
                    CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
                let context: IWbemContext =
                    CoCreateInstance(&WbemContext, None, CLSCTX_INPROC_SERVER)?;
                let services = locator.ConnectServer(
                    &BSTR::from(namespace),
                    &BSTR::new(),
                    &BSTR::new(),
                    &BSTR::new(),
                    0,
                    &BSTR::new(),
                    &context,
                )?;
                let enumerator = services.ExecQuery(
                    &BSTR::from("WQL"),
                    &BSTR::from(query),
                    WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
                    &context,
                )?;

                let mut rows = Vec::new();
                loop {
                    // The safe `Next` wrapper is not used here: on this WMI
                    // enumerator it passed a slice whose element type made the
                    // provider fault. Calling the documented vtable entry with
                    // an explicit `IWbemClassObject*` array keeps the ABI exact.
                    let mut raw: [*mut std::ffi::c_void; 1] = [std::ptr::null_mut()];
                    let mut returned = 0u32;
                    let hr = (windows::core::Interface::vtable(&enumerator).Next)(
                        windows::core::Interface::as_raw(&enumerator),
                        WBEM_INFINITE as i32,
                        1,
                        raw.as_mut_ptr(),
                        &mut returned,
                    );
                    if hr.is_err() {
                        break;
                    }
                    let objects: Vec<Option<IWbemClassObject>> = raw
                        .iter()
                        .map(|pointer| {
                            (!pointer.is_null())
                                .then(|| windows::core::imp::from_abi(*pointer).ok())
                                .flatten()
                        })
                        .collect();
                    if returned == 0 {
                        break;
                    }
                    for object in objects.iter().take(returned as usize).flatten() {
                        let mut values = HashMap::new();
                        for property in properties {
                            let mut variant = VARIANT::default();
                            let wide: Vec<u16> = property
                                .encode_utf16()
                                .chain(std::iter::once(0))
                                .collect();
                            let status = object.Get(
                                windows::core::PCWSTR(wide.as_ptr()),
                                0,
                                &mut variant,
                                None,
                                None,
                            );
                            if status.is_ok() {
                                values.insert((*property).to_string(), classify(&variant));
                            }
                        }
                        rows.push(Row { values });
                    }
                }
                Ok(rows)
            })();
            if initialized {
                CoUninitialize();
            }
            result.map_err(|error| error.to_string())
        }
    }

    #[allow(unsafe_op_in_unsafe_fn)]
    fn classify(variant: &windows::Win32::System::Variant::VARIANT) -> Value {
        if let Ok(text) = windows::core::BSTR::try_from(variant) {
            return Value::Text(text.display().to_string());
        }
        if let Ok(number) = f64::try_from(variant) {
            return Value::Number(number);
        }
        if let Ok(number) = u64::try_from(variant) {
            return Value::Number(number as f64);
        }
        if let Ok(number) = i64::try_from(variant) {
            return Value::Number(number as f64);
        }
        Value::Other
    }
}

/* -------------------------------------------------------------------- tests */

#[cfg(test)]
mod tests {
    use super::*;

    /// These tests read the real machine through shared caches. Serialize them
    /// so one test's WMI read cannot replace another test's cached sample.
    static LIVE_HARDWARE_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn live_hardware_lock() -> std::sync::MutexGuard<'static, ()> {
        LIVE_HARDWARE_TEST_LOCK
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    fn push_structure(table: &mut Vec<u8>, kind: u8, fields: &[u8], strings: &[&str]) {
        table.push(kind);
        table.push((fields.len() + 4) as u8);
        table.extend_from_slice(&[0x00, 0x00]);
        table.extend_from_slice(fields);
        for value in strings {
            table.extend_from_slice(value.as_bytes());
            table.push(0);
        }
        if strings.is_empty() {
            table.push(0);
        }
        table.push(0);
    }

    fn memory_device(size_mb: u16, locator: u8, kind: u8, speed: u16) -> Vec<u8> {
        let mut fields = vec![0u8; 0x22];
        fields[0..2].copy_from_slice(&0x1100u16.to_le_bytes());
        fields[0x0C - 4..0x0E - 4].copy_from_slice(&size_mb.to_le_bytes());
        fields[0x10 - 4] = locator;
        fields[0x12 - 4] = kind;
        fields[0x15 - 4..0x17 - 4].copy_from_slice(&speed.to_le_bytes());
        fields[0x17 - 4] = 3;
        fields[0x1A - 4] = 4;
        fields[0x20 - 4..0x22 - 4].copy_from_slice(&2933u16.to_le_bytes());
        fields
    }

    #[test]
    fn smbios_memory_fixture_reads_modules_and_skips_empty_slots() {
        let mut table = vec![0u8, 3, 0, 0, 0, 0, 0, 0];
        push_structure(
            &mut table,
            17,
            &memory_device(16384, 1, 0x1A, 3200),
            &["DIMM_A1", "BANK 0", "Samsung", "M471A2G43AB2"],
        );
        push_structure(&mut table, 17, &memory_device(0, 1, 0, 0), &["DIMM_A2"]);
        push_structure(&mut table, 127, &[], &[]);

        let parsed = parse_smbios_memory(&table);
        assert_eq!(parsed.slots_total, 2);
        assert_eq!(parsed.modules.len(), 1);
        let module = &parsed.modules[0];
        assert_eq!(module.slot, "DIMM_A1");
        assert_eq!(module.kind, "DDR4");
        assert_eq!(module.size_bytes, 16 * 1024 * 1024 * 1024);
        assert_eq!(module.speed_mts, Some(3200));
        assert_eq!(module.configured_speed_mts, Some(2933));
        assert_eq!(module.manufacturer.as_deref(), Some("Samsung"));
        assert_eq!(module.part_number.as_deref(), Some("M471A2G43AB2"));
        assert_eq!(parsed.total_bytes, Some(16 * 1024 * 1024 * 1024));
    }

    #[test]
    fn smbios_memory_fixture_reads_named_strings() {
        let mut table = vec![0u8; 8];
        let mut fields = memory_device(8192, 1, 0x1D, 5600);
        fields[0x17 - 4] = 3;
        fields[0x1A - 4] = 0;
        push_structure(&mut table, 17, &fields, &["DIMM_B1", "BANK 1", "Crucial"]);
        push_structure(&mut table, 127, &[], &[]);

        let parsed = parse_smbios_memory(&table);
        assert_eq!(parsed.modules.len(), 1);
        assert_eq!(parsed.modules[0].slot, "DIMM_B1");
        assert_eq!(parsed.modules[0].kind, "DDR5");
        assert_eq!(parsed.modules[0].manufacturer.as_deref(), Some("Crucial"));
        assert!(parsed.modules[0].part_number.is_none());
    }

    #[test]
    fn smbios_parser_tolerates_truncated_tables() {
        let table = vec![0u8; 8];
        let parsed = parse_smbios_memory(&table);
        assert!(parsed.modules.is_empty());
        assert_eq!(parsed.total_bytes, None);

        let mut truncated = vec![0u8; 8];
        truncated.extend_from_slice(&[17, 0x22, 0, 0]);
        let parsed = parse_smbios_memory(&truncated);
        assert!(parsed.modules.is_empty());
    }

    #[test]
    fn kelvin_tenths_convert_to_celsius() {
        assert_eq!(kelvin_tenths_to_celsius(3000), Some(26.9));
        assert_eq!(kelvin_tenths_to_celsius(0), None);
        assert_eq!(kelvin_tenths_to_celsius(9999), None);
    }

    #[test]
    fn implausible_temperatures_are_reported_as_missing() {
        assert_eq!(plausible_celsius(45.4), Some(45.4));
        assert_eq!(plausible_celsius(0.0), Some(0.0));
        assert_eq!(plausible_celsius(-40.0), None);
        assert_eq!(plausible_celsius(200.0), None);
        assert_eq!(plausible_celsius(f64::NAN), None);
    }

    #[test]
    fn memory_type_names_cover_the_common_modules() {
        assert_eq!(memory_type_name(0x1A), "DDR4");
        assert_eq!(memory_type_name(0x1D), "DDR5");
        assert_eq!(memory_type_name(255), "Unknown");
    }

    #[test]
    fn cached_reads_keep_the_original_sample_time() {
        let _guard = live_hardware_lock();
        let first_profile = read_profile();
        std::thread::sleep(std::time::Duration::from_millis(25));
        let second_profile = read_profile();
        assert_eq!(first_profile.captured_at, second_profile.captured_at);

        let first_thermal = read_thermal();
        std::thread::sleep(std::time::Duration::from_millis(25));
        let second_thermal = read_thermal();
        assert_eq!(first_thermal.captured_at, second_thermal.captured_at);
    }

    #[test]
    fn cpuid_brand_is_the_fallback_when_the_registry_name_is_blank() {
        assert_eq!(
            preferred_cpu_name("", "AMD Ryzen 7 5700X 8-Core Processor"),
            "AMD Ryzen 7 5700X 8-Core Processor"
        );
        assert_eq!(
            preferred_cpu_name("   ", "AMD Ryzen 7 5700X 8-Core Processor"),
            "AMD Ryzen 7 5700X 8-Core Processor"
        );
        assert_eq!(
            preferred_cpu_name("AMD Ryzen 7 5700X 8-Core Processor", "CPUID Brand"),
            "AMD Ryzen 7 5700X 8-Core Processor"
        );
        assert_eq!(preferred_cpu_name("", "  "), "");
    }

    #[test]
    fn profile_names_the_processor_and_never_returns_blank_fields() {
        let _guard = live_hardware_lock();
        let profile = read_profile();
        assert!(!profile.cpu.name.trim().is_empty());
        assert!(profile.cpu.logical_processors > 0);
        assert!(profile.cpu.cores > 0);
        assert!(profile.cpu.cores <= profile.cpu.logical_processors);
        assert!(!profile.cpu.vendor.trim().is_empty());
    }

    #[test]
    fn thermal_sensors_are_explicit_about_availability() {
        let _guard = live_hardware_lock();
        let snapshot = read_thermal();
        for sensor in &snapshot.sensors {
            assert_eq!(sensor.available, sensor.celsius.is_some());
            assert!(!sensor.source.trim().is_empty());
            assert!(!sensor.label.trim().is_empty());
        }
    }

    #[test]
    fn clock_values_outside_a_plausible_range_are_left_blank() {
        let readings = clocks_from_readings(vec![(0, 4200), (1, 0), (2, 30_000)], 4);
        assert!(readings.available);
        assert_eq!(readings.cores[0].current_mhz, Some(4200));
        assert_eq!(readings.cores[1].current_mhz, None);
        assert_eq!(readings.cores[2].current_mhz, None);
        assert_eq!(readings.cores[3].current_mhz, None);
        assert_eq!(
            readings.note.as_deref(),
            Some("1 of 4 logical processors reported a current clock; the rest are left blank.")
        );

        let none = clocks_from_readings(vec![], 1);
        assert!(!none.available);
        assert!(none.note.is_some());
    }

    #[test]
    fn thermal_payload_exposes_the_camel_case_clock_shape() {
        let _guard = live_hardware_lock();
        let payload = serde_json::to_value(read_thermal()).expect("thermal snapshot serializes");
        assert!(payload.get("clocks").is_some());
        assert!(payload["clocks"].get("source").is_some());
        assert!(payload["clocks"].get("available").is_some());
        if let Some(core) = payload["clocks"]["cores"].as_array().and_then(|rows| rows.first()) {
            assert!(core.get("currentMhz").is_some());
        }
    }

    #[test]
    fn per_core_clocks_report_their_source_and_availability() {
        let _guard = live_hardware_lock();
        let snapshot = read_thermal();
        assert_eq!(snapshot.clocks.source, CLOCK_SOURCE);
        assert_eq!(
            snapshot.clocks.available,
            snapshot
                .clocks
                .cores
                .iter()
                .any(|core| core.current_mhz.is_some())
        );
        for core in &snapshot.clocks.cores {
            if let Some(mhz) = core.current_mhz {
                assert!((100..=20_000).contains(&mhz));
            }
        }
        let readings: Vec<String> = snapshot
            .clocks
            .cores
            .iter()
            .map(|core| {
                format!(
                    "{}={}",
                    core.index,
                    core.current_mhz
                        .map(|mhz| format!("{mhz} MHz"))
                        .unwrap_or_else(|| "not reported".into())
                )
            })
            .collect();
        println!(
            "core clocks: source={} available={} readings=[{}] note={:?}",
            snapshot.clocks.source,
            snapshot.clocks.available,
            readings.join(", "),
            snapshot.clocks.note
        );
    }
}
