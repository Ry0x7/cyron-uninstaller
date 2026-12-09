import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

import { Activity } from "./Activity";
import { ACTIVITY_TOTALS_NOTE } from "./activityCopy";

const store = new Map<string, string>();

beforeEach(() => {
  store.clear();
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

describe("Activity summary", () => {
  it("labels combined totals as activity, not current disk usage", () => {
    const html = renderToStaticMarkup(<Activity embedded />);

    expect(html).toContain("Data involved");
    expect(html).toContain("Scanned and moved, added together");
    expect(html).toContain("Files and folders");
    expect(html).toContain(ACTIVITY_TOTALS_NOTE.split("'")[0]);
    expect(html).toContain("current disk usage");
    expect(html).not.toContain("Data processed");
    expect(html).not.toContain("Files either way");
  });
});
