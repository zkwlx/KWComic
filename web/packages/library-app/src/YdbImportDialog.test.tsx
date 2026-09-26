import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import { createMockClient, type IpcClient, type YdbImportRequest } from "@comic-suite/ipc";

import { YdbImportDialog } from "./YdbImportDialog";

describe("YdbImportDialog", () => {
  it("显示匹配结果，默认不覆盖，导入后回调刷新", async () => {
    const requests: YdbImportRequest[] = [];
    const base = createMockClient();
    const ipc: IpcClient = {
      ...base,
      ydbImport: async (request) => {
        requests.push(request);
        return { matched: 2, unmatched: 1, labelsAdded: 1, listsAdded: 0 };
      },
    };
    const onStatus = vi.fn();
    const onApplied = vi.fn();
    const onClose = vi.fn();
    render(
      <YdbImportDialog
        ipc={ipc}
        path="/tmp/info.ydb"
        preview={{
          total: 3,
          matched: 2,
          unmatched: 1,
          entries: [
            { hash: "aaaa1111", title: "星落", series: "Starfall", number: "7", status: "matched" },
            { hash: "bbbb2222", title: "", series: "", number: "", status: "unmatched" },
          ],
        }}
        onClose={onClose}
        onStatus={onStatus}
        onApplied={onApplied}
      />,
    );

    expect(screen.getByTestId("ydb-preview-summary")).toHaveTextContent(
      "共 3 条 · 按哈希匹配 2 条 · 未匹配 1 条",
    );
    expect(screen.getAllByTestId("ydb-preview-row")).toHaveLength(2);
    expect(screen.getByText("未匹配")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "导入（2 条）" }));
    await waitFor(() => expect(requests).toEqual([{ path: "/tmp/info.ydb", overwrite: false }]));
    expect(onStatus).toHaveBeenCalledWith(
      "已导入 2 条（未匹配 1 条，标签 +1 / 列表 +0）",
    );
    expect(onApplied).toHaveBeenCalled();
    expect(onClose).toHaveBeenCalled();

    // 勾选覆盖后再次导入会带上 overwrite=true
    fireEvent.click(screen.getByLabelText("覆盖已有元数据"));
    fireEvent.click(screen.getByRole("button", { name: "导入（2 条）" }));
    await waitFor(() => expect(requests[1]).toEqual({ path: "/tmp/info.ydb", overwrite: true }));
  });

  it("没有匹配项时禁用导入按钮", () => {
    const ipc = createMockClient();
    render(
      <YdbImportDialog
        ipc={ipc}
        path="/tmp/empty.ydb"
        preview={{ total: 1, matched: 0, unmatched: 1, entries: [] }}
        onClose={() => undefined}
        onStatus={() => undefined}
        onApplied={() => undefined}
      />,
    );
    expect(screen.getByRole("button", { name: "导入（0 条）" })).toBeDisabled();
  });
});
