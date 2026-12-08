import { describe, expect, it } from "vitest";
import { thermalCapturedLabel, thermalTimeLabel } from "./useThermalSensors";

describe("thermal capture labels", () => {
  it("formats the backend's milliseconds since the epoch", () => {
    const label = thermalTimeLabel(Date.now() - 5_000);
    expect(label).toMatch(/^\d{2}:\d{2}:\d{2} · Just now$/);
    expect(thermalCapturedLabel(Date.now() - 5_000)).toMatch(
      /^Read \d{2}:\d{2}:\d{2} · Just now$/,
    );
  });

  it("does not invent a time when there is no reading", () => {
    expect(thermalTimeLabel(null)).toBe("no reading yet");
    expect(thermalCapturedLabel(0)).toBe("No reading yet");
  });
});
