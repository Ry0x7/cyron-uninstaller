import { useCallback, useEffect, useRef, useState, type RefObject } from "react";
import { api, errorMessage } from "../../lib/api";
import { relativeTime } from "../../lib/format";
import type { ThermalSnapshot } from "../../lib/types";

/** How long the thermal sources take to answer; the backend bounds WMI to 3 s. */
export const THERMAL_INTERVAL_MS = 10_000;

export type ThermalStatus = "idle" | "reading" | "ready" | "failed";

export interface ThermalReadout {
  snapshot: ThermalSnapshot | null;
  status: ThermalStatus;
  error: string | null;
  /** Read every source again. Concurrent calls share the in-flight read. */
  read: () => Promise<void>;
}

/**
 * One owner for the slow, best-effort sensor read: temperatures and the
 * per-core clock from the same Windows counters. Monitor and Hardware consume
 * the same snapshot, status and error, so they cannot disagree about freshness
 * or failure. A manual read and the poll share one in-flight guard; a poll
 * never retries a failed read, so the failure state stays put until the person
 * chooses Try again.
 */
export function useThermalSensors(
  active: boolean,
  containerRef: RefObject<HTMLElement | null>,
  intervalMs = THERMAL_INTERVAL_MS,
): ThermalReadout {
  const [snapshot, setSnapshot] = useState<ThermalSnapshot | null>(null);
  const [status, setStatus] = useState<ThermalStatus>("idle");
  const [error, setError] = useState<string | null>(null);
  const mounted = useRef(true);
  const inFlight = useRef(false);
  // A failed read stays on screen until the person asks again. Polling would
  // otherwise flip the failure back to "reading" every ten seconds.
  const lastReadFailed = useRef(false);

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  const read = useCallback(async () => {
    if (inFlight.current) return;
    inFlight.current = true;
    setStatus("reading");
    setError(null);
    try {
      const next = await api.readThermalSensors();
      lastReadFailed.current = false;
      if (!mounted.current) return;
      setSnapshot(next);
      setStatus("ready");
    } catch (caught) {
      lastReadFailed.current = true;
      if (!mounted.current) return;
      setError(errorMessage(caught));
      setStatus("failed");
    } finally {
      inFlight.current = false;
    }
  }, []);

  useEffect(() => {
    if (!active) return;
    const tick = () => {
      if (lastReadFailed.current) return;
      if (document.visibilityState !== "visible") return;
      const slot = containerRef.current?.closest<HTMLElement>(".view-slot");
      if (slot?.hidden) return;
      void read();
    };
    tick();
    const timer = window.setInterval(tick, intervalMs);
    return () => window.clearInterval(timer);
  }, [active, containerRef, intervalMs, read]);

  return { snapshot, status, error, read };
}

/** The backend and preview return milliseconds since the Unix epoch. */
export function thermalTimeLabel(capturedAt: number | null | undefined): string {
  if (!capturedAt) return "no reading yet";
  const date = new Date(capturedAt);
  if (Number.isNaN(date.getTime())) return "no reading yet";
  const time = date.toLocaleTimeString("en-GB", {
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
  });
  return `${time} · ${relativeTime(capturedAt / 1000)}`;
}

export function thermalCapturedLabel(capturedAt: number | null | undefined): string {
  return capturedAt ? `Read ${thermalTimeLabel(capturedAt)}` : "No reading yet";
}
