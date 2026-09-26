import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import {
  createMockClient,
  type DuplicatesDeleteRequest,
  type DuplicatesReportDto,
} from "@comic-suite/ipc";

import { DuplicatesDialog } from "./DuplicatesDialog";

function report(): DuplicatesReportDto {
  return {
    totalWastedBytes: 2_048_000,
    ignoredGroupCount: 1,
    groups: [
      {
        hash: "abc123",
        comicInfoId: 10,
        title: "星落",
        series: "Starfall",
        number: "7",
        wastedBytes: 2_048_000,
        differences: ["页数不同：80 / 81"],
        ignored: false,
        copies: [
          {
            comicId: 1,
            fileName: "a.cbz",
            path: "Starfall/a.cbz",
            sizeBytes: 1_024_000,
            numPages: 80,
            mtime: 1_700_000_000,
            read: false,
            currentPage: 1,
            missing: false,
            suggestedKeeper: true,
          },
          {
            comicId: 2,
            fileName: "b.cbz",
            path: "Starfall/b.cbz",
            sizeBytes: 1_024_000,
            numPages: 81,
            mtime: 1_700_000_100,
            read: true,
            currentPage: 12,
            missing: false,
            suggestedKeeper: false,
          },
        ],
      },
    ],
  };
}

describe("DuplicatesDialog", () => {
  it("默认保留建议项，可改保留项并删除其它副本", async () => {
    const deletes: DuplicatesDeleteRequest[] = [];
    const confirm = vi.spyOn(window, "confirm").mockReturnValue(true);
    const base = createMockClient({ libraryComicCount: 2 });
    const ipc = {
      ...base,
      duplicates: async () => report(),
      duplicatesDelete: async (request: DuplicatesDeleteRequest) => {
        deletes.push(request);
        return { deleted: request.deleteComicIds.length, failures: [] };
      },
    };
    const onStatus = vi.fn();
    render(
      <DuplicatesDialog
        ipc={ipc}
        onClose={() => undefined}
        onStatus={onStatus}
        onApplied={() => undefined}
      />,
    );

    await waitFor(() => expect(screen.getByTestId("duplicate-group")).toBeInTheDocument());
    expect(screen.getByText(/1 组重复/)).toBeInTheDocument();
    expect(screen.getByText(/已忽略 1 组/)).toBeInTheDocument();
    expect(screen.getByText("页数不同：80 / 81")).toBeInTheDocument();

    // 默认保留建议项 a.cbz，b.cbz 已勾选删除；把保留项改成 b.cbz 后删除 a.cbz
    expect(screen.getByLabelText("保留 Starfall/a.cbz")).toBeChecked();
    fireEvent.click(screen.getByLabelText("保留 Starfall/b.cbz"));
    fireEvent.click(screen.getByRole("button", { name: "移入废纸篓（1 个）" }));

    await waitFor(() => expect(deletes).toHaveLength(1));
    expect(deletes[0]).toEqual({ keepComicId: 2, deleteComicIds: [1] });
    expect(confirm).toHaveBeenCalledWith(expect.stringContaining("预计释放"));
    expect(onStatus).toHaveBeenCalledWith(expect.stringContaining("已移入废纸篓 1 个副本"));
    confirm.mockRestore();
  });

  it("忽略此组后刷新报告", async () => {
    const ignored: Array<[string, boolean]> = [];
    let loads = 0;
    const base = createMockClient({ libraryComicCount: 2 });
    const ipc = {
      ...base,
      duplicates: async () => {
        loads += 1;
        return loads === 1 ? report() : { groups: [], totalWastedBytes: 0, ignoredGroupCount: 1 };
      },
      duplicatesIgnore: async (hash: string, flag: boolean) => {
        ignored.push([hash, flag]);
      },
    };
    render(
      <DuplicatesDialog
        ipc={ipc}
        onClose={() => undefined}
        onStatus={() => undefined}
        onApplied={() => undefined}
      />,
    );

    await waitFor(() => expect(screen.getByTestId("duplicate-group")).toBeInTheDocument());
    fireEvent.click(screen.getByRole("button", { name: "忽略此组" }));
    await waitFor(() => expect(ignored).toEqual([["abc123", true]]));
    await waitFor(() => expect(screen.getByText("没有发现重复项。")).toBeInTheDocument());
  });
});
