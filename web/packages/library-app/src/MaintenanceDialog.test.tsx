import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import { createMockClient, type BackupEntryDto, type IpcClient } from "@comic-suite/ipc";

import { MaintenanceDialog } from "./MaintenanceDialog";
import { DamagedLibraryDialog } from "./DamagedLibraryDialog";

function entry(overrides: Partial<BackupEntryDto> = {}): BackupEntryDto {
  return {
    id: 7,
    filePath: "/comics/.comiclibrarian/backups/2026-09-26T10-00-00.db",
    kind: "manual",
    sizeBytes: 2048,
    createdAt: 1_800_000_000,
    exists: true,
    ...overrides,
  };
}

describe("MaintenanceDialog", () => {
  it("立即备份 → 历史刷新 → 恢复（先隔离当前库）", async () => {
    const restored: number[] = [];
    const onApplied = vi.fn();
    const confirm = vi.spyOn(window, "confirm").mockReturnValue(true);
    let backups: BackupEntryDto[] = [];
    const base = createMockClient();
    const ipc: IpcClient = {
      ...base,
      maintenanceBackups: async () => backups,
      maintenanceBackup: async (kind) => {
        const created = entry({ kind, id: 9 });
        backups = [created];
        return created;
      },
      maintenanceRestore: async (backupId) => {
        restored.push(backupId);
        return {
          source: "/comics/.comiclibrarian/backups/2026-09-26T10-00-00.db",
          recoveryCopy: "/comics/.comiclibrarian/recovery/2026-09-26T11-00-00.db",
          versionBefore: 12,
          versionAfter: 12,
        };
      },
    };
    const onStatus = vi.fn();
    render(
      <MaintenanceDialog
        ipc={ipc}
        onClose={() => undefined}
        onStatus={onStatus}
        onApplied={onApplied}
      />,
    );

    expect(await screen.findByText(/还没有备份/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "立即备份" }));
    await waitFor(() => expect(screen.getAllByTestId("backup-row")).toHaveLength(1));
    expect(onStatus).toHaveBeenCalledWith(expect.stringContaining("已备份到"));

    fireEvent.click(screen.getByRole("button", { name: "恢复" }));
    await waitFor(() => expect(restored).toEqual([9]));
    expect(confirm).toHaveBeenCalledWith(expect.stringContaining("recovery/"));
    expect(onStatus).toHaveBeenCalledWith(expect.stringContaining("已从备份恢复"));
    expect(onApplied).toHaveBeenCalled();
    confirm.mockRestore();
  });

  it("快速检查显示修复动作，检查失败时提示需要恢复或重建", async () => {
    const deep: boolean[] = [];
    const base = createMockClient();
    const ipc: IpcClient = {
      ...base,
      maintenanceBackups: async () => [],
      maintenanceRepair: async (flag) => {
        deep.push(flag);
        return {
          ok: false,
          quickCheck: "database disk image is malformed",
          actions: [],
          problems: ["quick_check: database disk image is malformed"],
        };
      },
    };
    render(
      <MaintenanceDialog
        ipc={ipc}
        onClose={() => undefined}
        onStatus={() => undefined}
        onApplied={() => undefined}
      />,
    );
    fireEvent.click(await screen.findByTestId("repair-quick"));
    await waitFor(() => expect(deep).toEqual([false]));
    expect(await screen.findByTestId("maintenance-report")).toHaveTextContent(
      "需要从备份恢复或重建",
    );
    expect(await screen.findByTestId("maintenance-error")).toBeInTheDocument();
  });
});

describe("DamagedLibraryDialog", () => {
  it("先尝试修复，再从自动备份恢复", async () => {
    const retried: string[] = [];
    const restored: number[] = [];
    const base = createMockClient();
    const ipc: IpcClient = {
      ...base,
      maintenanceRepairPath: async () => ({
        ok: true,
        quickCheck: "ok",
        actions: ["REINDEX", "VACUUM"],
        problems: [],
      }),
      maintenanceDiagnose: async (path) => ({
        path,
        dbExists: true,
        ok: true,
        quickCheck: "ok",
        problems: [],
        version: 12,
        comics: 3,
        backups: [entry({ kind: "auto" })],
      }),
      maintenanceRestorePath: async (_path, backupId) => {
        restored.push(backupId);
        return {
          source: "/comics/.comiclibrarian/backups/auto.db",
          recoveryCopy: "/comics/.comiclibrarian/recovery/broken.db",
          versionBefore: 12,
          versionAfter: 12,
        };
      },
    };
    render(
      <DamagedLibraryDialog
        ipc={ipc}
        diagnosis={{
          path: "/comics",
          dbExists: true,
          ok: false,
          quickCheck: "database disk image is malformed",
          problems: ["quick_check: database disk image is malformed"],
          version: 12,
          comics: 3,
          backups: [entry({ kind: "auto" })],
        }}
        onClose={() => undefined}
        onRetry={() => retried.push("/comics")}
      />,
    );

    expect(screen.getByTestId("damaged-dialog")).toHaveTextContent("库受损");
    fireEvent.click(screen.getByRole("button", { name: "尝试修复" }));
    await waitFor(() =>
      expect(screen.getByTestId("damaged-message")).toHaveTextContent("REINDEX"),
    );

    fireEvent.click(screen.getByRole("button", { name: "恢复这份" }));
    await waitFor(() => expect(restored).toEqual([7]));
    expect(retried).toEqual(["/comics"]);
  });
});
