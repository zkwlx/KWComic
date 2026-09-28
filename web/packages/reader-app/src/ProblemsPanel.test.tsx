import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import type { PageProblemDto } from "@comic-suite/ipc";

import { ProblemsPanel } from "./ProblemsPanel";

const PROBLEMS: PageProblemDto[] = [
  { page: 2, kind: "corrupt", reason: "invalid CRC", skipped: false },
  { page: 5, kind: "truncated", reason: "文件被截断", skipped: true },
];

describe("ProblemsPanel", () => {
  it("列出问题页与原因，并支持复制详情", async () => {
    const writeText = vi.fn(async (_text: string) => undefined);
    Object.assign(navigator, { clipboard: { writeText } });
    const onStatus = vi.fn();
    render(
      <ProblemsPanel
        fileName="corrupt.cbz"
        problems={PROBLEMS}
        onSkip={async () => undefined}
        onClose={() => undefined}
        onStatus={onStatus}
      />,
    );

    const items = screen.getAllByTestId("problem-item");
    expect(items).toHaveLength(2);
    expect(items[0]).toHaveTextContent("第 2 页");
    expect(items[0]).toHaveTextContent("内容损坏");
    expect(items[1]).toHaveTextContent("已跳过");

    fireEvent.click(screen.getByRole("button", { name: "复制详情" }));
    await waitFor(() => expect(writeText).toHaveBeenCalledTimes(1));
    const text = writeText.mock.calls[0]?.[0] ?? "";
    expect(text).toContain("文件：corrupt.cbz");
    expect(text).toContain("第 2 页 · 内容损坏 · invalid CRC");
    expect(text).not.toContain("/Users/");
    expect(onStatus).toHaveBeenCalledWith("已复制问题详情（不含完整路径）");
  });

  it("跳过损坏页时回调问题页，并在全部跳过后隐藏跳过按钮", async () => {
    const onSkip = vi.fn(async (_page: number) => undefined);
    const { rerender } = render(
      <ProblemsPanel
        fileName="corrupt.cbz"
        problems={[PROBLEMS[0] as PageProblemDto]}
        onSkip={onSkip}
        onClose={() => undefined}
        onStatus={() => undefined}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "跳过损坏页继续阅读" }));
    await waitFor(() => expect(onSkip).toHaveBeenCalledWith(2));

    rerender(
      <ProblemsPanel
        fileName="corrupt.cbz"
        problems={[{ page: 2, kind: "corrupt", reason: "invalid CRC", skipped: true }]}
        onSkip={onSkip}
        onClose={() => undefined}
        onStatus={() => undefined}
      />,
    );
    expect(screen.queryByRole("button", { name: "跳过此页" })).not.toBeInTheDocument();
    expect(screen.getByTestId("problem-item")).toHaveTextContent("已跳过");
  });
});
