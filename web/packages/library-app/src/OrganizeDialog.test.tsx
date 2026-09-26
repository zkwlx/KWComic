import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import {
  createMockClient,
  type ComicRowDto,
  type OrganizeApplyRequest,
  type OrganizeRenameRowDto,
} from "@comic-suite/ipc";

import { OrganizeDialog } from "./OrganizeDialog";

function comic(id: number, fileName: string, series: string, number: string): ComicRowDto {
  return {
    id,
    fileName,
    path: fileName,
    pageCount: 10,
    hasCover: false,
    title: "",
    series,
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

function row(comicId: number, current: string, target: string): OrganizeRenameRowDto {
  return {
    comicId,
    currentName: current,
    targetName: target,
    status: "will_rename",
    targetPath: target,
    detail: "",
  };
}

describe("OrganizeDialog", () => {
  it("预览 → 手改目标名 → 应用 → 撤销", async () => {
    const applied: OrganizeApplyRequest[] = [];
    const undone: number[] = [];
    const base = createMockClient({ libraryComicCount: 2 });
    const ipc = {
      ...base,
      organizePreview: async () => [
        row(1, "messy0.cbz", "Starfall 006.cbz"),
        { ...row(2, "messy1.cbz", "Starfall 007.cbz"), status: "conflict", detail: "目标已存在" },
      ],
      organizeApply: async (request: OrganizeApplyRequest) => {
        applied.push(request);
        return { runId: 42, renamed: 1, skipped: 1, failed: 0, failures: [] };
      },
      organizeUndo: async (runId: number) => {
        undone.push(runId);
        return { restored: 1, failed: 0, failures: [] };
      },
    };
    const onStatus = vi.fn();
    render(
      <OrganizeDialog
        ipc={ipc}
        mode="rename"
        comics={[comic(1, "messy0.cbz", "Starfall", "6"), comic(2, "messy1.cbz", "Starfall", "7")]}
        onClose={() => undefined}
        onStatus={onStatus}
        onApplied={() => undefined}
      />,
    );

    // 预览（300ms 防抖）后只显示需要变更的项
    await waitFor(() => expect(screen.getAllByTestId("organize-row")).toHaveLength(2));
    expect(screen.getByText("将重命名")).toBeInTheDocument();
    expect(screen.getByText("冲突")).toBeInTheDocument();

    // 手改第 1 行的目标名 → 变成 manual_change，应用时带上手改值
    fireEvent.change(screen.getByLabelText("目标名 messy0.cbz"), {
      target: { value: "我改的名字.cbz" },
    });
    expect(screen.getByText("手工修改")).toBeInTheDocument();

    // 只有「将重命名 / 手工修改」两态会被应用；冲突行仍会回传但计入跳过
    fireEvent.click(screen.getByRole("button", { name: "应用（1 项）" }));
    await waitFor(() => expect(applied).toHaveLength(1));
    expect(applied[0]?.rows[0]?.targetName).toBe("我改的名字.cbz");
    expect(applied[0]?.rows[0]?.status).toBe("manual_change");

    // 汇总 + 撤销
    expect(await screen.findByTestId("organize-summary")).toHaveTextContent(
      "1 个已处理 / 1 个跳过 / 0 个失败",
    );
    fireEvent.click(screen.getByRole("button", { name: "撤销本次操作" }));
    await waitFor(() => expect(undone).toEqual([42]));
    expect(onStatus).toHaveBeenCalledWith("已撤销 1 个");
  });

  it("整理模式按路径模板预览并支持移出列表", async () => {
    const previews: string[] = [];
    const base = createMockClient({ libraryComicCount: 1 });
    const ipc = {
      ...base,
      organizeFolderPreview: async (request: { template: string }) => {
        previews.push(request.template);
        return [
          {
            ...row(1, "messy0.cbz", "Starfall/messy0.cbz"),
            detail: "新目录: /lib/Starfall",
          },
        ];
      },
      organizeFolderApply: async () => ({
        runId: 7,
        renamed: 1,
        skipped: 0,
        failed: 0,
        failures: [],
      }),
    };
    render(
      <OrganizeDialog
        ipc={ipc}
        mode="folder"
        comics={[comic(1, "messy0.cbz", "Starfall", "6")]}
        onClose={() => undefined}
        onStatus={() => undefined}
        onApplied={() => undefined}
      />,
    );

    await waitFor(() => expect(previews.length).toBeGreaterThan(0));
    expect(previews[0]).toBe("{series}/Vol.{volume}/");
    expect(screen.getByTestId("organize-row")).toHaveTextContent("新目录");

    // 移出列表后没有可应用项
    fireEvent.click(screen.getByRole("button", { name: "移出列表" }));
    await waitFor(() =>
      expect(screen.getByRole("button", { name: "应用（0 项）" })).toBeDisabled(),
    );
  });
});
