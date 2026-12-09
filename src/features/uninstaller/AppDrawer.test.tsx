import { renderToStaticMarkup } from "react-dom/server";
import type { ReactNode } from "react";
import { describe, expect, it, vi } from "vitest";
import type { InstalledApp } from "../../lib/types";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("../../components/ui", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../components/ui")>();
  return {
    ...actual,
    Drawer: ({
      open,
      children,
      footer,
    }: {
      open: boolean;
      children: ReactNode;
      footer?: ReactNode;
    }) => (open ? <div>{children}{footer}</div> : null),
  };
});

import { AppDrawer } from "./AppDrawer";

function app(overrides: Partial<InstalledApp> = {}): InstalledApp {
  return {
    id: "machine-64|fixture",
    name: "Fixture App",
    version: "1.0",
    publisher: "Fixture",
    installLocation: "C:\\Apps\\Fixture",
    installDate: null,
    uninstallString: "C:\\Apps\\Fixture\\uninstall.exe /S",
    quietUninstallString: null,
    displayIcon: null,
    estimatedSize: null,
    hive: "machine-64",
    scope: "machine",
    architecture: "x64",
    isProtected: false,
    source: "win32",
    uninstallSupport: "standard",
    confidence: "confirmed",
    detectionReason: null,
    registryKeyName: "Fixture",
    ...overrides,
  };
}

function render(target: InstalledApp): string {
  return renderToStaticMarkup(<AppDrawer app={target} onClose={() => {}} />);
}

describe("AppDrawer removal actions", () => {
  it("labels the standard controls in plain language and declares their modes", () => {
    const html = render(app());

    expect(html).toContain("Use the app");
    expect(html).toContain("own uninstaller");
    expect(html).toContain("Remove files and settings");
    expect(html).toContain('id="uninstall-action-standard"');
    expect(html).toContain('id="uninstall-action-forced"');
    expect(html).not.toContain("Safe Uninstall");
    expect(html).not.toContain("Forced Removal");
    expect(html).not.toContain("Vendor uninstaller");
    expect(html).toContain("Running now");
    expect(html).toContain("Remove app");
    expect(html).toContain("Leftover files");
  });

  it("keeps the install folder and registry details behind Technical details", () => {
    const html = render(app());
    const technical = html.indexOf("Technical details");
    const installFolder = html.indexOf("Install folder");
    const registry = html.indexOf("Registry view");

    expect(technical).toBeGreaterThan(-1);
    expect(installFolder).toBeGreaterThan(technical);
    expect(registry).toBeGreaterThan(technical);
    expect(html.indexOf("C:\\Apps\\Fixture")).toBeGreaterThan(technical);
  });

  it("opens the broken listing mode for a broken app, not forced removal", () => {
    const html = render(app({ uninstallSupport: "missing", uninstallString: null }));

    expect(html).toContain("Remove the broken listing only");
    expect(html).toContain('id="uninstall-action-clean_entry"');
    expect(html).not.toContain('id="uninstall-action-forced"');
    expect(html).not.toContain('id="uninstall-action-standard"');
    expect(html).not.toContain("Safe Uninstall");
    expect(html).not.toContain("Forced Removal");
    expect(html).toContain("Uninstaller missing");
  });

  it("uses the Windows removal action for a Store package", () => {
    const html = render(app({ source: "store", uninstallSupport: "store_managed" }));

    expect(html).toContain("Remove with Windows");
    expect(html).toContain('id="uninstall-action-store"');
    expect(html).not.toContain('id="uninstall-action-standard"');
    expect(html).not.toContain("Safe Uninstall");
  });
});
