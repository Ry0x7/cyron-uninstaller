import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { formatDateTime } from "../../lib/format";
import type { CoreClocks } from "../../lib/types";
import { CurrentClocks, hardwareReadTime, sensorBadge } from "./HardwareView";

const source = "Windows Processor Information counters";

function clocks(overrides: Partial<CoreClocks> = {}): CoreClocks {
  return {
    source,
    available: false,
    cores: [],
    note: null,
    ...overrides,
  };
}


describe("Hardware timestamps", () => {
  it("treats the profile capturedAt as milliseconds", () => {
    const capturedAt = 1_765_000_000_000;
    expect(hardwareReadTime(capturedAt)).toBe(formatDateTime(capturedAt / 1000));
    expect(hardwareReadTime(capturedAt)).not.toBe(formatDateTime(capturedAt));
    expect(hardwareReadTime(null)).toBe("—");
  });
});

describe("sensor badges", () => {
  it("names the actual source instead of the sensor kind", () => {
    expect(sensorBadge("LibreHardwareMonitor")).toBe("LHM");
    expect(sensorBadge("OpenHardwareMonitor")).toBe("OHM");
    expect(sensorBadge("ACPI thermal zone")).toBe("ACPI");
    expect(sensorBadge("Storage IOCTL")).toBe("IOCTL");
    expect(sensorBadge("WMI thermal zone")).toBe("WMI");
    expect(sensorBadge("Contoso Sensor")).toBe("Contoso");
    expect(sensorBadge("  ")).toBe("Unknown");
  });
});

describe("CurrentClocks", () => {
  it("shows the per-core values and names their source", () => {
    const html = renderToStaticMarkup(
      <CurrentClocks
        clocks={clocks({
          available: true,
          cores: [
            { index: 0, currentMhz: 3900 },
            { index: 1, currentMhz: null },
            { index: 2, currentMhz: 4100 },
          ],
          note: "2 of 3 logical processors reported a current clock; the rest are left blank.",
        })}
        capturedAt={Date.now()}
        reading={false}
        failed={false}
        error={null}
      />,
    );

    expect(html).toContain("Current clock");
    expect(html).toContain(source);
    expect(html).toContain("3.90 GHz");
    expect(html).toContain("4.10 GHz");
    expect(html).toContain("—");
    expect(html).toContain("2 of 3 logical processors");
    expect(html).toContain("rated frequency × % Processor Performance");
    expect(html).not.toContain("No per-core clock source answered");
  });

  it("says so instead of inventing a frequency when the source does not answer", () => {
    const html = renderToStaticMarkup(
      <CurrentClocks
        clocks={clocks({
          note: "Windows returned no plausible current clock; no frequency is shown.",
        })}
        capturedAt={Date.now()}
        reading={false}
        failed={false}
        error={null}
      />,
    );

    expect(html).toContain("No per-core clock source answered");
    expect(html).toContain(source);
    expect(html).toContain("Windows returned no plausible current clock");
    expect(html).not.toContain("GHz");
  });

  it("shows a busy state while the shared read is pending", () => {
    const html = renderToStaticMarkup(
      <CurrentClocks
        clocks={null}
        capturedAt={null}
        reading
        failed={false}
        error={null}
      />,
    );

    expect(html).toContain("role=\"status\"");
    expect(html).toContain("Reading Windows Processor Information counters…");
  });

  it("reports a failed read without stale values presented as current", () => {
    const html = renderToStaticMarkup(
      <CurrentClocks
        clocks={null}
        capturedAt={null}
        reading={false}
        failed
        error="PDH could not read the processor counters"
      />,
    );

    expect(html).toContain("The processor clock read failed");
    expect(html).toContain("PDH could not read the processor counters");
  });
});
