import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";

vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

import { AnalyzerActions } from "./AnalyzerActions";

describe("AnalyzerActions", () => {
  it("distinguishes a recoverable Recycle Bin move from permanent deletion", () => {
    const html = renderToStaticMarkup(
      <AnalyzerActions
        selected={null}
        paths={new Set()}
        onSelectionChange={() => {}}
        onChanged={() => {}}
        scope="C:\\Users"
      />,
    );

    expect(html).toContain("Move to Recycle Bin…");
    expect(html).toContain("Delete permanently…");
    expect(html).toContain("Recycle Bin moves can be undone from Windows");
    expect(html).toContain("Permanent deletion cannot be undone");
    expect(html).not.toContain("Permanently delete…");
  });
});
