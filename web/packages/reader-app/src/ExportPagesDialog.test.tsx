import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import { createMockClient, type IpcClient, type ReaderExportRequest, type ReaderStateDto } from "@comic-suite/ipc";

import { ExportPagesDialog, type ExportPreset } from "./ExportPagesDialog";

// 事件总线在单测里不存在：替换成可手动触发的订阅表
const handlers = vi.hoisted(() => new Map<string, (payload: unknown) => void>());

vi.mock("@comic-suite/ipc", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@comic-suite/ipc")>();
  return {
    ...actual,
    subscribe: async (event: string, handler: (payload: unknown) => void) => {
      handlers.set(event, handler);
      return () => handlers.delete(event);
    },
  };
});

function state(): ReaderStateDto {
  return {
    rawOnly: false,
    sessionId: "sess-1",
    key: "f:abc123:4096",
    title: "星落 7.cbz",
    pageCount: 12,
    currentPage: 5,
    read: false,
    bookmarks: [-1, -1, -1],
    layout: { mode: "double", direction: "leftToRight", coverSingle: true, offset: 0 },
    spreads: [[1], [2, 3]],
    imageFilters: "",
    rotation: 0,
    pageRotations: {},
  };
}

function rangePreset(): ExportPreset {
  return {
    mode: "range",
    range: "5-6",
    dir: "/tmp/out",
    format: "jpg",
    quality: 90,
    applyFilters: false,
    naming: { kind: "pattern", prefix: "星落 7" },
  };
}

function client(overrides: Partial<IpcClient> = {}): IpcClient {
  return { ...createMockClient({ pageCount: 12 }), ...overrides };
}

describe("ExportPagesDialog", () => {
  it("exports without prompting when there are no conflicting files", async () => {
    const exportPages = vi.fn(async (_request: ReaderExportRequest) => undefined);
    render(
      <ExportPagesDialog
        ipc={client({ exportConflicts: async () => [], exportPages })}
        session={state()}
        namePrefix="星落 7"
        preset={rangePreset()}
        onClose={() => undefined}
        onStatus={() => undefined}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "开始导出" }));
    await waitFor(() => expect(exportPages).toHaveBeenCalledTimes(1));
    expect(exportPages.mock.calls[0]?.[0]).toMatchObject({
      sessionId: "sess-1",
      range: "5-6",
      dir: "/tmp/out",
      format: "jpg",
      overwrite: "skip",
      naming: { kind: "pattern", prefix: "星落 7" },
    });
  });

  it("asks before overwriting existing files", async () => {
    const exportPages = vi.fn(async (_request: ReaderExportRequest) => undefined);
    render(
      <ExportPagesDialog
        ipc={client({
          exportConflicts: async () => ["/tmp/out/星落 7 - 第5页.jpg"],
          exportPages,
        })}
        session={state()}
        namePrefix="星落 7"
        preset={rangePreset()}
        onClose={() => undefined}
        onStatus={() => undefined}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "开始导出" }));
    await waitFor(() => expect(screen.getByTestId("export-conflict")).toBeInTheDocument());
    expect(exportPages).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("button", { name: "跳过" }));
    await waitFor(() => expect(exportPages).toHaveBeenCalledTimes(1));
    expect(exportPages.mock.calls[0]?.[0]?.overwrite).toBe("skip");
  });

  it("reports invalid ranges and blocks the export", async () => {
    const exportPages = vi.fn(async (_request: ReaderExportRequest) => undefined);
    render(
      <ExportPagesDialog
        ipc={client({ exportConflicts: async () => [], exportPages })}
        session={state()}
        namePrefix="星落 7"
        preset={rangePreset()}
        onClose={() => undefined}
        onStatus={() => undefined}
      />,
    );

    fireEvent.change(screen.getByLabelText("页码范围"), { target: { value: "9-99" } });
    expect(screen.getByTestId("export-range-error")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "开始导出" })).toBeDisabled();
    expect(exportPages).not.toHaveBeenCalled();
  });

  it("starts immediately for ⌘S and shows the summary from the done event", async () => {
    const exportPages = vi.fn(async (_request: ReaderExportRequest) => undefined);
    const onStatus = vi.fn();
    render(
      <ExportPagesDialog
        ipc={client({ exportPages })}
        session={state()}
        namePrefix="星落 7"
        preset={{
          ...rangePreset(),
          mode: "save",
          range: "5",
          naming: { kind: "exact", fileName: "第5页.jpg" },
        }}
        onClose={() => undefined}
        onStatus={onStatus}
      />,
    );

    await waitFor(() => expect(exportPages).toHaveBeenCalledTimes(1));
    expect(exportPages.mock.calls[0]?.[0]).toMatchObject({
      overwrite: "overwrite",
      naming: { kind: "exact", fileName: "第5页.jpg" },
    });

    handlers.get("reader-export-done")?.({
      written: 1,
      skipped: 0,
      failed: 0,
      cancelled: false,
      pages: [5],
      dir: "/tmp/out",
    });
    await waitFor(() =>
      expect(screen.getByTestId("export-summary")).toHaveTextContent("已导出 1 张"),
    );
    expect(onStatus).toHaveBeenCalledWith("已导出 1 张 · /tmp/out");
  });

  it("cancels a running export", async () => {
    const cancelExport = vi.fn(async () => true);
    const exportPages = vi.fn(async (_request: ReaderExportRequest) => undefined);
    render(
      <ExportPagesDialog
        ipc={client({
          exportConflicts: async () => [],
          exportPages,
          cancelExport,
        })}
        session={state()}
        namePrefix="星落 7"
        preset={rangePreset()}
        onClose={() => undefined}
        onStatus={() => undefined}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "开始导出" }));
    await waitFor(() => expect(screen.getByTestId("export-progress")).toBeInTheDocument());
    fireEvent.click(screen.getByRole("button", { name: "取消" }));
    await waitFor(() => expect(cancelExport).toHaveBeenCalledTimes(1));
  });
});
