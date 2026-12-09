import { useCallback, useEffect, useRef, useState } from "react";
import { IconInfo, IconRefresh, IconShield } from "../../components/Icons";
import { Badge, Banner, Button, Panel, Spinner } from "../../components/ui";
import { api, errorMessage } from "../../lib/api";
import { formatBytes, formatDateTime } from "../../lib/format";
import type { CoreClocks, HardwareProfile, ThermalSensor } from "../../lib/types";
import { formatSpeed } from "./monitorModel";
import { thermalTimeLabel, type ThermalReadout } from "./useThermalSensors";
import "./hardware.css";

function Specs({ items }: { items: [string, React.ReactNode][] }) {
  return (
    <dl className="hw-specs">
      {items.map(([label, value]) => (
        <div className="hw-specs__row" key={label}>
          <dt>{label}</dt>
          <dd>{value ?? "—"}</dd>
        </div>
      ))}
    </dl>
  );
}

function temperature(value: number | null): string {
  if (value === null || !Number.isFinite(value)) return "—";
  return `${value.toFixed(value >= 100 ? 0 : 1)} °C`;
}

/**
 * `formatDateTime` takes Unix seconds. Both HardwareProfile.capturedAt and
 * ThermalSnapshot.capturedAt are milliseconds, so convert at this boundary
 * rather than changing the shared date helper and every other caller.
 */
export function hardwareReadTime(capturedAt: number | null | undefined): string {
  return formatDateTime(capturedAt === null || capturedAt === undefined ? capturedAt : capturedAt / 1000);
}

/** The badge names where the reading came from; the kind is not a source. */
export function sensorBadge(source: string): string {
  const trimmed = source.trim();
  if (!trimmed) return "Unknown";
  const normalized = trimmed.toLowerCase();
  if (normalized.includes("librehardware")) return "LHM";
  if (normalized.includes("openhardware")) return "OHM";
  if (normalized.includes("acpi")) return "ACPI";
  if (normalized.includes("ioctl")) return "IOCTL";
  if (normalized.includes("wmi")) return "WMI";
  const token = trimmed.split(/\s+/)[0];
  return token.length > 12 ? `${token.slice(0, 11)}…` : token;
}

function SensorTile({ sensor }: { sensor: ThermalSensor }) {
  return (
    <article
      className={`hw-sensor${sensor.available ? "" : " hw-sensor--empty"}`}
      title={sensor.detail ?? undefined}
    >
      <header className="hw-sensor__head">
        <span className="hw-sensor__label">{sensor.label}</span>
        <Badge tone={sensor.kind === "cpu" ? "accent" : "neutral"}>
          {sensorBadge(sensor.source)}
        </Badge>
      </header>
      <div className="hw-sensor__value numeric">{temperature(sensor.celsius)}</div>
      <p className="hw-sensor__source">{sensor.source}</p>
      {!sensor.available && sensor.detail && (
        <p className="hw-sensor__detail">{sensor.detail}</p>
      )}
    </article>
  );
}

export function CurrentClocks({
  clocks,
  capturedAt,
  reading,
  failed,
  error,
}: {
  clocks: CoreClocks | null | undefined;
  capturedAt: number | null | undefined;
  reading: boolean;
  failed: boolean;
  error: string | null;
}) {
  const readAt = capturedAt ? thermalTimeLabel(capturedAt) : null;
  const cores = clocks?.cores ?? [];
  const available = Boolean(clocks?.available);
  const reported = cores.filter((core) => core.currentMhz !== null).length;

  return (
    <div className="hw-clocks">
      <div className="hw-clocks__head">
        <span className="hw-instructions__label">Current clock</span>
        {clocks && <span className="hw-clocks__source">{clocks.source}</span>}
      </div>

      {!clocks && (
        <div className="hw-clocks__pending" role="status">
          {reading ? <Spinner size={13} /> : null}
          <p className="hw-note">
            {reading
              ? "Reading Windows Processor Information counters…"
              : failed
                ? `The processor clock read failed${error ? `: ${error}` : ""}. Use Read sensors to try again.`
                : "No processor clock reading is available yet."}
          </p>
        </div>
      )}

      {clocks && available && (
        <ul className="hw-clocks__grid" aria-label="Current clock per logical processor">
          {cores.map((core) => (
            <li className="hw-clock" key={core.index}>
              <span className="hw-clock__core">CPU {core.index}</span>
              <span
                className="hw-clock__value numeric"
                title={core.currentMhz === null ? clocks.note ?? clocks.source : clocks.source}
              >
                {formatSpeed(core.currentMhz)}
              </span>
            </li>
          ))}
        </ul>
      )}

      {clocks && !available && (
        <div className="hw-clock-empty">
          <strong>No per-core clock source answered</strong>
          <p>
            {clocks.note ??
              "Windows returned no plausible current clock. No frequency is shown."}
          </p>
        </div>
      )}

      {clocks && available && (
        <p className="hw-clock__method">
          Calculated as rated frequency × % Processor Performance; one value per logical
          processor, and firmware may round it.
        </p>
      )}

      {clocks && available && clocks.note && <p className="hw-note">{clocks.note}</p>}

      {failed && clocks && available && (
        <p className="hw-note">
          The latest read failed; these values are from {readAt ?? "the last successful read"}.
        </p>
      )}

      {clocks && (
        <p className="hw-clock__stamp">
          {available
            ? reported === cores.length
              ? `${cores.length} logical processors`
              : `${reported} of ${cores.length} logical processors reported`
            : "No per-core clock"}
          {readAt ? ` · ${available ? "read" : "checked"} ${readAt}` : ""}
          {reading ? " · refreshing…" : ""}
        </p>
      )}
    </div>
  );
}

export function HardwareView({ thermal }: { thermal: ThermalReadout }) {
  const [profile, setProfile] = useState<HardwareProfile | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [refreshing, setRefreshing] = useState(false);
  const alive = useRef(true);
  const readThermal = thermal.read;

  const loadAll = useCallback(
    async (quiet = false) => {
      if (!quiet) setRefreshing(true);
      try {
        const next = await api.readHardwareProfile();
        if (alive.current) {
          setProfile(next);
          setError(null);
        }
      } catch (caught) {
        if (alive.current) setError(errorMessage(caught));
      } finally {
        if (alive.current) {
          setLoading(false);
          setRefreshing(false);
        }
      }
      // The shared hook already reads on mount; a manual Refresh asks both
      // sources together so the page cannot show one fresh and one stale.
      if (!quiet) await readThermal();
    },
    [readThermal],
  );

  useEffect(() => {
    alive.current = true;
    void loadAll(true);
    return () => {
      alive.current = false;
    };
  }, [loadAll]);

  if (loading && !profile) {
    return (
      <div className="hw hw--loading" aria-busy="true">
        <p className="hw-note">
          Reading this PC's processor, firmware and memory records…
        </p>
      </div>
    );
  }

  if (!profile) {
    return (
      <Banner
        tone="danger"
        actions={
          <Button size="sm" variant="ghost" onClick={() => void loadAll()}>
            Try again
          </Button>
        }
      >
        {error ?? "The hardware inventory could not be read."}
      </Banner>
    );
  }

  const { cpu, mainboard, memory } = profile;
  const snapshot = thermal.snapshot;
  const sensors = snapshot?.sensors ?? [];
  const availableSensors = sensors.filter((sensor) => sensor.available);
  // The empty state already explains that no source answered; keep the note
  // list for the source-specific access/WMI failures that add information.
  const notes = (snapshot?.notes ?? []).filter(
    (note) => sensors.length > 0 || !note.startsWith("No temperature source answered."),
  );
  const reading = thermal.status === "idle" || thermal.status === "reading";
  const failed = thermal.status === "failed";
  const readAt = snapshot ? thermalTimeLabel(snapshot.capturedAt) : null;
  const status = reading
    ? snapshot
      ? `Refreshing… · last ${readAt}`
      : "Reading…"
    : failed
      ? snapshot
        ? `Read failed · last ${readAt}`
        : "Read failed"
      : null;

  return (
    <div className="hw">
      <header className="hw-hero">
        <div className="hw-hero__identity">
          <span className="hw-eyebrow">Processor</span>
          <h2 className="hw-hero__name">{cpu.name}</h2>
          <p className="hw-hero__meta">
            {cpu.vendor}
            <span aria-hidden="true"> · </span>
            {cpu.cores} cores / {cpu.logicalProcessors} logical processors
            {cpu.baseSpeedMhz ? (
              <>
                <span aria-hidden="true"> · </span>
                {formatSpeed(cpu.baseSpeedMhz)} base
              </>
            ) : null}
          </p>
        </div>
        <div className="hw-hero__actions">
          <span className="hw-captured">
            Read {hardwareReadTime(profile.capturedAt)}
          </span>
          <Button
            size="sm"
            variant="secondary"
            icon={<IconRefresh size={13} />}
            loading={refreshing}
            onClick={() => void loadAll()}
          >
            Refresh
          </Button>
        </div>
      </header>

      {error && (
        <Banner tone="caution" actions={
          <Button size="sm" variant="ghost" onClick={() => setError(null)}>
            Dismiss
          </Button>
        }>
          {error}
        </Banner>
      )}

      <div className="hw-grid">
        <Panel
          title="Processor"
          subtitle="Identity comes from CPUID and the registry; nothing is guessed."
        >
          <Specs
            items={[
              ["Vendor", cpu.vendor],
              ["Family / model / stepping", `${cpu.family} / ${cpu.model} / ${cpu.stepping}`],
              ["Base speed", formatSpeed(cpu.baseSpeedMhz)],
              ["Max speed", formatSpeed(cpu.maxSpeedMhz)],
              ["Sockets", cpu.sockets],
              ["Cores / logical", `${cpu.cores} / ${cpu.logicalProcessors}`],
              ["L1 cache", cpu.l1CacheBytes ? formatBytes(cpu.l1CacheBytes) : "—"],
              ["L2 cache", cpu.l2CacheBytes ? formatBytes(cpu.l2CacheBytes) : "—"],
              ["L3 cache", cpu.l3CacheBytes ? formatBytes(cpu.l3CacheBytes) : "—"],
              ["Virtualization", cpu.virtualization ? "Supported" : "Not reported"],
              ["Hypervisor", cpu.hypervisorPresent ? "Running" : "Not detected"],
            ]}
          />
          <CurrentClocks
            clocks={snapshot?.clocks}
            capturedAt={snapshot?.capturedAt}
            reading={reading}
            failed={failed}
            error={thermal.error}
          />
          <div className="hw-instructions">
            <span className="hw-instructions__label">Instruction sets</span>
            {cpu.instructions.length ? (
              <ul className="hw-chips" aria-label="Instruction sets reported by CPUID">
                {cpu.instructions.map((instruction) => (
                  <li className="hw-chip" key={instruction}>
                    {instruction}
                  </li>
                ))}
              </ul>
            ) : (
              <p className="hw-note">CPUID did not publish an instruction set list.</p>
            )}
          </div>
        </Panel>

        <Panel
          title="Mainboard & BIOS"
          subtitle="The firmware description Windows publishes for this machine."
        >
          <Specs
            items={[
              ["Motherboard", mainboard.manufacturer ?? "—"],
              ["Model", mainboard.product ?? "—"],
              ["Version", mainboard.version ?? "—"],
              ["BIOS vendor", mainboard.biosVendor ?? "—"],
              ["BIOS version", mainboard.biosVersion ?? "—"],
              ["BIOS date", mainboard.biosDate ?? "—"],
            ]}
          />
          <p className="hw-caveat">
            <IconShield size={13} />
            These values describe what the firmware reports, not the physical
            condition of the board.
          </p>
        </Panel>

        <Panel
          className="hw-panel--wide"
          title="Memory modules"
          subtitle="Read from the raw SMBIOS table, including empty slots."
        >
          <div className="hw-memory-summary">
            <span className="hw-memory-total numeric">
              {memory.totalBytes ? formatBytes(memory.totalBytes) : "—"}
            </span>
            <span className="hw-memory-meta">
              {memory.modules.length} installed
              {memory.slotsTotal > memory.modules.length
                ? ` · ${memory.slotsTotal - memory.modules.length} empty`
                : ""}
            </span>
          </div>
          {memory.modules.length ? (
            <div className="hw-table-wrap">
              <table className="hw-table">
                <caption className="sr-only">
                  Installed memory modules reported by SMBIOS
                </caption>
                <colgroup>
                  <col style={{ width: "16%" }} />
                  <col style={{ width: "9%" }} />
                  <col style={{ width: "11%" }} />
                  <col style={{ width: "12%" }} />
                  <col style={{ width: "13%" }} />
                  <col style={{ width: "16%" }} />
                  <col style={{ width: "23%" }} />
                </colgroup>
                <thead>
                  <tr>
                    <th scope="col">Slot</th>
                    <th scope="col">Type</th>
                    <th scope="col" className="is-numeric">
                      Size
                    </th>
                    <th scope="col" className="is-numeric">
                      Speed
                    </th>
                    <th scope="col" className="is-numeric">
                      Configured
                    </th>
                    <th scope="col">Manufacturer</th>
                    <th scope="col">Part number</th>
                  </tr>
                </thead>
                <tbody>
                  {memory.modules.map((module) => (
                    <tr key={module.slot}>
                      <td className="hw-table__slot" title={module.slot}>
                        {module.slot}
                      </td>
                      <td title={module.kind}>{module.kind}</td>
                      <td className="is-numeric numeric">{formatBytes(module.sizeBytes)}</td>
                      <td className="is-numeric numeric">
                        {module.speedMts ? `${module.speedMts} MT/s` : "—"}
                      </td>
                      <td className="is-numeric numeric">
                        {module.configuredSpeedMts ? `${module.configuredSpeedMts} MT/s` : "—"}
                      </td>
                      <td title={module.manufacturer ?? undefined}>{module.manufacturer ?? "—"}</td>
                      <td className="hw-table__part" title={module.partNumber ?? undefined}>
                        {module.partNumber ?? "—"}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          ) : (
            <div className="hw-memory-empty">
              <p className="hw-note">
                This firmware did not publish per-module SMBIOS records. Windows
                still reports the installed total, but slot, speed and part
                number cannot be verified.
              </p>
            </div>
          )}
        </Panel>

        <Panel
          className="hw-panel--wide hw-panel--thermal"
          title="Temperature sensors"
          subtitle="Only sources Windows or a running sensor service actually expose. Cyron installs no driver and infers nothing."
          actions={
            <>
              {status && <span className="hw-thermal-stamp">{status}</span>}
              <Button
                size="sm"
                variant="ghost"
                loading={reading}
                onClick={() => void thermal.read()}
              >
                {reading
                  ? snapshot
                    ? "Refreshing…"
                    : "Reading…"
                  : failed
                    ? "Try again"
                    : snapshot && sensors.length === 0
                      ? "Check again"
                      : snapshot
                        ? "Read sensors"
                        : "Check sensors"}
              </Button>
            </>
          }
        >
          {failed && (
            <div className="hw-thermal-alert">
              <Banner
                tone="caution"
                actions={
                  <Button size="sm" variant="ghost" onClick={() => void thermal.read()}>
                    Try again
                  </Button>
                }
              >
                <strong>The latest temperature read failed.</strong>{" "}
                {thermal.error ?? "The sensor read did not finish."}{" "}
                {snapshot
                  ? `The readings below are from ${readAt}; this attempt changed nothing.`
                  : "No temperature reading is available yet."}
              </Banner>
            </div>
          )}

          {!snapshot && reading && (
            <div className="hw-sensor-reading" role="status">
              <Spinner size={16} />
              <div>
                <strong>Reading temperature sources…</strong>
                <p>
                  ACPI thermal zones, a running LibreHardwareMonitor or
                  OpenHardwareMonitor service, and drive temperature properties.
                  This can take a few seconds.
                </p>
              </div>
            </div>
          )}

          {snapshot && sensors.length > 0 && (
            <div className="hw-sensors">
              {sensors.map((sensor) => (
                <SensorTile key={sensor.id} sensor={sensor} />
              ))}
            </div>
          )}

          {snapshot && sensors.length === 0 && (
            <div className="hw-sensor-empty">
              <span className="hw-sensor-empty__icon" aria-hidden="true">
                <IconInfo size={18} />
              </span>
              <div>
                <h3>No temperature source answered</h3>
                <p>
                  Windows has no supported user-mode CPU die sensor. Cyron reads
                  ACPI thermal zones, an already-running LibreHardwareMonitor or
                  OpenHardwareMonitor service, and the storage temperature
                  property of physical disks. At the last successful read, none
                  of those exposed a reading, so CPU temperature is left
                  unclaimed rather than estimated.
                </p>
              </div>
            </div>
          )}

          {snapshot && sensors.length > 0 && availableSensors.length === 0 && (
            <p className="hw-note">
              Sensors were found but none returned a plausible reading. Scroll
              to each tile for the reason its source gave.
            </p>
          )}

          {notes.length > 0 && (
            <ul className="hw-notes" aria-label="Sensor notes">
              {notes.map((note) => (
                <li key={note}>{note}</li>
              ))}
            </ul>
          )}

          {snapshot && (
            <p className="hw-sensor-stamp">
              Read {readAt}
              {reading ? " · refreshing…" : ""}
            </p>
          )}

          <p className="hw-caveat">
            <IconInfo size={13} />
            Temperature depends on the firmware and the sensor provider. Values
            are shown with their source; fan speed and voltage are not available
            without a kernel driver, which Cyron will not install. A reading is
            only a snapshot: the capture time says how old it is.
          </p>
        </Panel>
      </div>

      {profile.notes.length > 0 && (
        <ul className="hw-notes hw-notes--inventory" aria-label="Inventory notes">
          {profile.notes.map((note) => (
            <li key={note}>{note}</li>
          ))}
        </ul>
      )}
    </div>
  );
}
