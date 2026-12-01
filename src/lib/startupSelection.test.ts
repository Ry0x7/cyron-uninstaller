import { beforeEach, describe, expect, it, vi } from "vitest";
import { ask } from "@tauri-apps/plugin-dialog";
import { api } from "./api";
import { setSelectedStartupItems } from "./startupSelection";

vi.mock("@tauri-apps/plugin-dialog", () => ({ ask: vi.fn() }));
vi.mock("./api", () => ({ api: { setStartupItemEnabled: vi.fn() }, errorMessage: String }));

const first = { id: "first", name: "First", enabled: true, canToggle: true, isProtected: false };
const protectedItem = { ...first, id: "protected", name: "Protected", isProtected: true };
const disabledItem = { ...first, id: "disabled", name: "Disabled", enabled: false };

describe("setSelectedStartupItems", () => {
  beforeEach(() => vi.resetAllMocks());

  it("asks once and leaves every startup entry unchanged on cancellation", async () => {
    vi.mocked(ask).mockResolvedValue(false);
    expect(await setSelectedStartupItems([first, protectedItem], false)).toBeNull();
    expect(ask).toHaveBeenCalledOnce();
    expect(api.setStartupItemEnabled).not.toHaveBeenCalled();
  });

  it("changes only eligible entries and continues after an item fails", async () => {
    const second = { ...first, id: "second", name: "Second" };
    vi.mocked(ask).mockResolvedValue(true);
    vi.mocked(api.setStartupItemEnabled)
      .mockRejectedValueOnce("Permission denied")
      .mockResolvedValueOnce({ ...second, enabled: false, command: "fixture.exe", location: "fixture", publisher: null });
    const result = await setSelectedStartupItems([first, protectedItem, second, disabledItem], false);
    expect(ask).toHaveBeenCalledOnce();
    expect(api.setStartupItemEnabled).toHaveBeenCalledTimes(2);
    expect(api.setStartupItemEnabled).toHaveBeenNthCalledWith(1, first.id, false);
    expect(api.setStartupItemEnabled).toHaveBeenNthCalledWith(2, second.id, false);
    expect(result?.updated.map((item) => item.id)).toEqual([second.id]);
    expect(result?.errors).toEqual(["First: Permission denied"]);
  });
});
