import { describe, expect, it } from "vitest";
import { matchesQuery, readPrefs, selectedRows, sortRows, toggleShownRows, type ListPrefs } from "./listView";

const defaults: ListPrefs = { sort: "size", dir: "desc", filter: "all" };
const allowed = { sorts: ["size", "name"], filters: ["all", "safe"] };

describe("bulk selection", () => {
  it("uses only eligible rows from the current view in display order", () => {
    const shown = [{ id: "b" }, { id: "a" }, { id: "unchecked" }];
    const checked = new Set(["a", "hidden", "protected", "b"]);
    expect(selectedRows(shown, (row) => row.id, checked)).toEqual(shown.slice(0, 2));
  });

  it("selects or deselects the shown set and drops stale hidden checks", () => {
    const shown = ["b", "a"];
    const checked = new Set(["a", "hidden"]);
    const all = toggleShownRows(shown, checked);
    expect([...all]).toEqual(shown);
    expect(toggleShownRows(shown, all).size).toBe(0);
    expect([...checked]).toEqual(["a", "hidden"]);
  });
});

describe("sortRows", () => {
  const rows = [
    { name: "b10", size: 5 },
    { name: "b2", size: null },
    { name: "a", size: 20 },
  ];

  it("sorts numbers and keeps rows without a value last in both directions", () => {
    expect(sortRows(rows, (r) => r.size, "asc").map((r) => r.name)).toEqual(["b10", "a", "b2"]);
    expect(sortRows(rows, (r) => r.size, "desc").map((r) => r.name)).toEqual(["a", "b10", "b2"]);
  });

  it("sorts text naturally and case-insensitively", () => {
    expect(sortRows(rows, (r) => r.name, "asc").map((r) => r.name)).toEqual(["a", "b2", "b10"]);
  });

  it("is stable for equal keys and does not mutate its input", () => {
    const tied = [{ id: 1 }, { id: 2 }, { id: 3 }];
    expect(sortRows(tied, () => 1, "desc").map((r) => r.id)).toEqual([1, 2, 3]);
    sortRows(rows, (r) => r.name, "asc");
    expect(rows[0].name).toBe("b10");
  });
});

describe("matchesQuery", () => {
  it("requires every term, across fields, ignoring case", () => {
    expect(matchesQuery("chrome cache", "Google Chrome", "C:\\Cache")).toBe(true);
    expect(matchesQuery("chrome temp", "Google Chrome", "C:\\Cache")).toBe(false);
    expect(matchesQuery("  ", "anything")).toBe(true);
    expect(matchesQuery("x", null, undefined)).toBe(false);
  });
});

describe("readPrefs", () => {
  it("restores valid saved prefs", () => {
    const raw = JSON.stringify({ sort: "name", dir: "asc", filter: "safe" });
    expect(readPrefs(raw, defaults, allowed)).toEqual({ sort: "name", dir: "asc", filter: "safe" });
  });

  it("falls back per field when a saved value is no longer valid", () => {
    const raw = JSON.stringify({ sort: "gone", dir: "sideways", filter: "safe" });
    expect(readPrefs(raw, defaults, allowed)).toEqual({ sort: "size", dir: "desc", filter: "safe" });
  });

  it("falls back on missing or corrupt data", () => {
    expect(readPrefs(null, defaults, allowed)).toBe(defaults);
    expect(readPrefs("{nope", defaults, allowed)).toBe(defaults);
  });
});
