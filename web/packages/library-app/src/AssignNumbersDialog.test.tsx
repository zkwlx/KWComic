import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import {
  createMockClient,
  type AssignNumbersApplyRequest,
  type AssignNumberRowDto,
  type AssignNumbersPreviewRequest,
  type ComicRowDto,
} from "@comic-suite/ipc";

import { AssignNumbersDialog } from "./AssignNumbersDialog";

function comic(id: number, fileName: string, number: string): ComicRowDto {
  return {
    id,
    fileName,
    path: fileName,
    pageCount: 10,
    hasCover: false,
    title: "",
    series: "Starfall",
    number,
    writer: "",
    publisher: "",
    year: null,
    read: false,
    currentPage: 1,
    rating: 0,
    coverPage: 1,
    coverStamp: 0,
    missing: false,
    favorite: false,
    sizeBytes: 1024,
    addedAt: 1_800_000_000,
    typeId: 0,
  };
}

function row(
  comicId: number,
  fileName: string,
  oldNumber: string,
  newNumber: string,
  status: string,
  detail = "",
): AssignNumberRowDto {
  return {
    comicId,
    comicInfoId: comicId,
    fileName,
    series: "Starfall",
    oldNumber,
    newNumber,
    status,
    detail,
  };
}

describe("AssignNumbersDialog", () => {
  it("预览（含冲突）→ 应用 → 撤销本次编号", async () => {
    const previews: AssignNumbersPreviewRequest[] = [];
    const applied: AssignNumbersApplyRequest[] = [];
    const undone: number[] = [];
    const base = createMockClient({ libraryComicCount: 3 });
    const ipc = {
      ...base,
      assignNumbersPreview: async (request: AssignNumbersPreviewRequest) => {
        previews.push(request);
        return {
          rows: [
            row(1, "a.cbz", "", "1", "will_change"),
            row(2, "b.cbz", "9", "2", "will_change"),
            row(3, "taken.cbz", "", "3", "conflict", "期号 3 已被同系列的「old.cbz」占用"),
          ],
          conflicts: [
            { comicId: 3, series: "Starfall", number: "3", occupiedBy: ["old.cbz"] },
          ],
        };
      },
      assignNumbersApply: async (request: AssignNumbersApplyRequest) => {
        applied.push(request);
        return { runId: 42, assigned: 2, skipped: 1, failed: 0, failures: [] };
      },
      assignNumbersUndo: async (runId: number) => {
        undone.push(runId);
        return { restored: 2, failed: 0, failures: [] };
      },
      assignNumbersLast: async () => null,
    };
    const onStatus = vi.fn();
    render(
      <AssignNumbersDialog
        ipc={ipc}
        comics={[comic(1, "a.cbz", ""), comic(2, "b.cbz", "9"), comic(3, "taken.cbz", "")]}
        onClose={() => undefined}
        onStatus={onStatus}
        onApplied={() => undefined}
      />,
    );

    // 300ms 防抖后的预览：冲突行列出占用者
    await waitFor(() => expect(screen.getAllByTestId("assign-row")).toHaveLength(3));
    expect(screen.getAllByText("将编号")).toHaveLength(2);
    expect(screen.getByTestId("assign-conflicts")).toHaveTextContent("old.cbz");
    expect(previews[0]?.options).toEqual({ start: 1, step: 1, onlyEmpty: false });

    // 应用：只统计可写行，冲突行计入跳过
    fireEvent.click(screen.getByRole("button", { name: "应用（2 部）" }));
    await waitFor(() => expect(applied).toHaveLength(1));
    expect(applied[0]?.rows[2]?.status).toBe("conflict");
    expect(await screen.findByTestId("assign-summary")).toHaveTextContent(
      "2 部已编号 / 1 部跳过 / 0 部失败",
    );

    fireEvent.click(screen.getByRole("button", { name: "撤销本次编号" }));
    await waitFor(() => expect(undone).toEqual([42]));
    expect(onStatus).toHaveBeenCalledWith("已撤销 2 部的期号");
  });

  it("只处理未编号项时按紧凑序号预览，并提供撤销上一次入口", async () => {
    const previews: AssignNumbersPreviewRequest[] = [];
    const undoneLast: number[] = [];
    const base = createMockClient({ libraryComicCount: 2 });
    const ipc = {
      ...base,
      assignNumbersPreview: async (request: AssignNumbersPreviewRequest) => {
        previews.push(request);
        const rows = request.options.onlyEmpty
          ? [row(1, "a.cbz", "", "1", "will_change"), row(2, "b.cbz", "9", "", "skipped")]
          : [row(1, "a.cbz", "", "5", "will_change"), row(2, "b.cbz", "9", "6", "will_change")];
        return { rows, conflicts: [] };
      },
      assignNumbersLast: async () => ({ runId: 7, assigned: 4, startedAt: 1_700_000_000 }),
      assignNumbersUndo: async (runId: number) => {
        undoneLast.push(runId);
        return { restored: 4, failed: 0, failures: [] };
      },
    };
    render(
      <AssignNumbersDialog
        ipc={ipc}
        comics={[comic(1, "a.cbz", ""), comic(2, "b.cbz", "9")]}
        onClose={() => undefined}
        onStatus={() => undefined}
        onApplied={() => undefined}
      />,
    );

    // 起始编号改为 5 后重新预览，并勾选「只处理未编号项」
    fireEvent.change(screen.getByLabelText("起始编号"), { target: { value: "5" } });
    fireEvent.click(screen.getByLabelText("只处理未编号项"));
    await waitFor(() =>
      expect(previews.some((request) => request.options.start === 5 && request.options.onlyEmpty)).toBe(
        true,
      ),
    );
    await waitFor(() => expect(screen.getByText("已跳过")).toBeInTheDocument());
    expect(screen.getByRole("button", { name: "应用（1 部）" })).toBeEnabled();

    // 撤销上一次批量编号（打开时查到的批次）
    const undoLast = await screen.findByTestId("assign-undo-last");
    fireEvent.click(undoLast);
    await waitFor(() => expect(undoneLast).toEqual([7]));
  });
});
