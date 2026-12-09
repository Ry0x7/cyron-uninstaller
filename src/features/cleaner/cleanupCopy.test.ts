import { describe, expect, it } from "vitest";
import { cleanupBannerBody, cleanupPreviewNote } from "./cleanupCopy";

describe("cleanup copy", () => {
  it("explains quarantine as a holding area kept until the user deletes it", () => {
    const body = cleanupBannerBody(false);

    expect(body).toContain("holding area");
    expect(body).toContain("until you restore or delete them");
    expect(body).toContain("Deleting a batch is permanent");
    expect(body).not.toMatch(/7-day|seven days|purging/i);
  });

  it("keeps the read-only explanation unchanged", () => {
    expect(cleanupBannerBody(true)).toContain("measures and previews only");
  });

  it("names the restore path before warning about permanent deletion", () => {
    const note = cleanupPreviewNote();

    expect(note).toContain("History & Recovery");
    expect(note).toContain("Deleting a batch is permanent");
    expect(note).not.toContain("purge");
  });
});
