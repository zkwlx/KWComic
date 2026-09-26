import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import {
  createMockClient,
  type ComicMetadataDto,
  type ComicUpdateMetadataBatchRequest,
  type ComicUpdateMetadataRequest,
} from "@comic-suite/ipc";

import { MetadataEditor } from "./MetadataEditor";

const DETAIL: ComicMetadataDto = {
  title: "第 7 卷",
  series: "星落",
  number: "7",
  volume: "3",
  alternateSeries: "",
  alternateNumber: "",
  writer: "Smith",
  penciller: "",
  inker: "",
  colorist: "",
  letterer: "",
  coverArtist: "",
  editor: "",
  publisher: "Sky",
  genre: "科幻",
  notes: "",
  summary: "",
  typeId: 1,
  edited: false,
};

describe("MetadataEditor", () => {
  it("只提交被修改过的字段（单条，带乐观锁时间戳）", async () => {
    const updates: ComicUpdateMetadataRequest[] = [];
    const base = createMockClient({ libraryComicCount: 3 });
    const ipc = {
      ...base,
      comicMetadata: async () => ({ ...DETAIL, lastTimeMetadataSet: 1700000000 }),
      updateMetadata: async (request: ComicUpdateMetadataRequest) => {
        updates.push(request);
      },
    };
    const onSaved = vi.fn();
    render(
      <MetadataEditor
        ipc={ipc}
        comicId={1}
        fileName="book.cbz"
        onClose={() => undefined}
        onSaved={onSaved}
      />,
    );

    await waitFor(() => expect(screen.getByTestId("metadata-field-series")).toHaveValue("星落"));
    expect(screen.getByRole("button", { name: "保存（0 个字段）" })).toBeDisabled();

    fireEvent.change(screen.getByTestId("metadata-field-series"), {
      target: { value: "星落 第二部" },
    });
    fireEvent.click(screen.getByRole("button", { name: "保存（1 个字段）" }));

    await waitFor(() => expect(updates).toHaveLength(1));
    expect(updates[0]?.comicId).toBe(1);
    expect(updates[0]?.patch).toEqual({ series: "星落 第二部" });
    expect(updates[0]?.expectedEditedAt).toBe(1700000000);
    expect(onSaved).toHaveBeenCalledWith("已保存 1 个字段");
  });

  it("批量模式只提交触碰字段，并把清空的数字写成 null", async () => {
    const batches: ComicUpdateMetadataBatchRequest[] = [];
    const base = createMockClient({ libraryComicCount: 3 });
    const ipc = {
      ...base,
      updateMetadataBatch: async (request: ComicUpdateMetadataBatchRequest) => {
        batches.push(request);
        return request.comicIds.length;
      },
    };
    const onSaved = vi.fn();
    render(
      <MetadataEditor
        ipc={ipc}
        comicId={null}
        batchIds={[1, 2, 3]}
        onClose={() => undefined}
        onSaved={onSaved}
      />,
    );

    expect(screen.getByText("批量编辑（3 部）")).toBeInTheDocument();
    fireEvent.change(screen.getByTestId("metadata-field-publisher"), {
      target: { value: "Comic Suite" },
    });
    fireEvent.change(screen.getByTestId("metadata-field-year"), { target: { value: "2024" } });
    // 先填写再清空 = 显式把该字段写成 null（缺省字段不动）
    fireEvent.change(screen.getByTestId("metadata-field-count"), { target: { value: "12" } });
    fireEvent.change(screen.getByTestId("metadata-field-count"), { target: { value: "" } });
    fireEvent.click(screen.getByRole("button", { name: "保存（3 个字段）" }));

    await waitFor(() => expect(batches).toHaveLength(1));
    expect(batches[0]?.comicIds).toEqual([1, 2, 3]);
    expect(batches[0]?.patch).toEqual({ publisher: "Comic Suite", year: 2024, count: null });
    expect(onSaved).toHaveBeenCalledWith("已更新 3 部漫画的 3 个字段");
  });

  it("后端拒绝时展示错误且不关闭", async () => {
    const base = createMockClient({ libraryComicCount: 1 });
    const onClose = vi.fn();
    const ipc = {
      ...base,
      comicMetadata: async () => DETAIL,
      updateMetadata: async () => {
        throw new Error("年份必须在 1800–2100 之间");
      },
    };
    render(
      <MetadataEditor
        ipc={ipc}
        comicId={1}
        onClose={onClose}
        onSaved={() => undefined}
      />,
    );

    await waitFor(() => expect(screen.getByTestId("metadata-field-year")).toBeInTheDocument());
    fireEvent.change(screen.getByTestId("metadata-field-year"), { target: { value: "1700" } });
    fireEvent.click(screen.getByRole("button", { name: "保存（1 个字段）" }));

    await waitFor(() =>
      expect(screen.getByTestId("metadata-error")).toHaveTextContent("年份必须在 1800–2100"),
    );
    expect(onClose).not.toHaveBeenCalled();
  });

  it("写回失败时提示已保存到库内（LIB-21）", async () => {
    const base = createMockClient({ libraryComicCount: 1 });
    const onSaved = vi.fn();
    const ipc = {
      ...base,
      comicMetadata: async () => DETAIL,
      updateMetadata: async () => undefined,
      writebackMetadata: async () => {
        throw new Error("文件只读");
      },
    };
    render(
      <MetadataEditor
        ipc={ipc}
        comicId={1}
        onClose={() => undefined}
        onSaved={onSaved}
      />,
    );

    await waitFor(() => expect(screen.getByTestId("metadata-field-series")).toHaveValue("星落"));
    fireEvent.change(screen.getByTestId("metadata-field-series"), {
      target: { value: "写回失败也要保存" },
    });
    fireEvent.click(screen.getByRole("button", { name: "保存（1 个字段）" }));

    await waitFor(() =>
      expect(onSaved).toHaveBeenCalledWith("已保存 1 个字段（写回文件失败，已保存到库内）"),
    );
  });
});
