import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

import { ProcessesView } from "./ProcessesView";
import type { LivePerformance, LiveProcess } from "../../lib/types";

const store = new Map<string, string>();

beforeEach(() => {
  store.clear();
  // useListPrefs reads localStorage during render; the test runs in Node.
  Object.defineProperty(globalThis, "window", {
    configurable: true,
    value: {
      localStorage: {
        getItem: (key: string) => store.get(key) ?? null,
        setItem: (key: string, value: string) => void store.set(key, value),
        removeItem: (key: string) => void store.delete(key),
      },
    },
  });
});

function process(overrides: Partial<LiveProcess>): LiveProcess {
  return {
    pid: 100,
    name: "process.exe",
    path: "C:\\Program Files\\Process\\process.exe",
    cpuPercent: 1,
    workingSetBytes: 1024,
    privateBytes: 512,
    ioBytesPerSec: 0,
    hasWindow: true,
    isCritical: false,
    isCyron: false,
    ...overrides,
  };
}

function live(processes: LiveProcess[]): LivePerformance {
  return {
    capturedAt: 0,
    intervalMs: 1000,
    warm: true,
    cpu: { utilizationPercent: 24, userPercent: 20, kernelPercent: 4, perCorePercent: [24], speedMhz: 4200 },
    memory: {
      totalBytes: 8 * 1024 ** 3,
      availableBytes: 4 * 1024 ** 3,
      usedBytes: 4 * 1024 ** 3,
      usedPercent: 50,
      commitUsedBytes: 0,
      commitLimitBytes: 0,
      cachedBytes: 0,
      pagedPoolBytes: 0,
      nonpagedPoolBytes: 0,
      modifiedBytes: null,
      standbyBytes: null,
      freeBytes: null,
    },
    disks: [],
    networks: [],
    gpus: [],
    system: { processCount: processes.length, threadCount: 1, handleCount: 1, uptimeSeconds: 0 },
    processes,
    hardware: {
      cpuName: "CPU",
      baseSpeedMhz: 4200,
      sockets: 1,
      cores: 1,
      logicalProcessors: 1,
      l1CacheBytes: 0,
      l2CacheBytes: 0,
      l3CacheBytes: 0,
      installedMemoryBytes: null,
      gpuNames: [],
    },
    notes: [],
  };
}

describe("ProcessesView", () => {
  it("groups apps, background and Windows processes", () => {
    const html = renderToStaticMarkup(
      <ProcessesView
        live={live([
          process({ pid: 1, name: "Code.exe" }),
          process({ pid: 2, name: "worker.exe", hasWindow: false }),
          process({ pid: 3, name: "csrss.exe", isCritical: true, hasWindow: false }),
        ])}
        error={null}
      />,
    );
    expect(html).toContain("Apps");
    expect(html).toContain("Background processes");
    expect(html).toContain("Windows processes");
    expect(html).toContain("Code.exe");
    expect(html).toContain("worker.exe");
    expect(html).toContain("csrss.exe");
  });

  it("offers End task only where it can safely act", () => {
    const html = renderToStaticMarkup(
      <ProcessesView
        live={live([
          process({ pid: 1, name: "Code.exe" }),
          process({ pid: 2, name: "csrss.exe", isCritical: true, hasWindow: false }),
          process({ pid: 3, name: "Cyron.exe", isCyron: true }),
        ])}
        error={null}
      />,
    );
    // One actionable row: Code.exe. Critical and Cyron rows show the lock instead.
    expect(html.match(/procs__end/g)).toHaveLength(1);
    expect(html.match(/Protected from End task/g)).toHaveLength(2);
    expect(html).toContain("End task asks for a fresh approval before anything is terminated");
  });

  it("keeps the empty and error states honest", () => {
    const empty = renderToStaticMarkup(<ProcessesView live={live([])} error={null} />);
    expect(empty).toContain("No matching processes");

    const failed = renderToStaticMarkup(
      <ProcessesView live={null} error="The live sampler is unavailable." />,
    );
    expect(failed).toContain("Processes are unavailable");
    expect(failed).toContain("The live sampler is unavailable.");
  });
});
