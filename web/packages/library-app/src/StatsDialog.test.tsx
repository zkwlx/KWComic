import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { createMockClient, type IpcClient, type LibraryStatsDto } from "@comic-suite/ipc";

import { StatsDialog } from "./StatsDialog";
import { I18nProvider, createI18n } from "@comic-suite/ui";

import libraryZh from "../locales/zh-CN/library.json";

/** 统计面板的文案在 library 命名空间里，测试要显式装上 i18n。 */
function renderDialog(ipc: IpcClient) {
  const i18n = createI18n({ language: "zh-CN", resources: { "zh-CN": { library: libraryZh }, en: {} } });
  return render(
    <I18nProvider i18n={i18n}>
      <StatsDialog ipc={ipc} onClose={() => undefined} />
    </I18nProvider>,
  );
}

function stats(overrides: Partial<LibraryStatsDto> = {}): LibraryStatsDto {
  return {
    comics: 3,
    folders: 2,
    sizeBytes: 3 * 1024 * 1024,
    pages: 300,
    read: 1,
    unread: 1,
    inProgress: 1,
    favorite: 1,
    byRating: [
      { label: "0.0", count: 2, sizeBytes: 2_000_000 },
      { label: "4.5", count: 1, sizeBytes: 1_000_000 },
    ],
    byType: [{ label: "1", count: 3, sizeBytes: 3_000_000 }],
    byPublisher: [
      { label: "某某社", count: 2, sizeBytes: 2_000_000 },
      { label: "未知", count: 1, sizeBytes: 1_000_000 },
    ],
    byDecade: [{ label: "1990", count: 1, sizeBytes: 1_000_000 }],
    recentDays: [
      { label: "1699660800", count: 1, sizeBytes: 0 },
      { label: "1699747200", count: 0, sizeBytes: 0 },
    ],
    largest: [
      { comicId: 1, fileName: "a.cbz", sizeBytes: 2_000_000, pageCount: 120 },
    ],
    sampled: false,
    sampleStep: 1,
    ...overrides,
  };
}

describe("StatsDialog", () => {
  it("展示总量、阅读状态与各维度分布", async () => {
    const base = createMockClient();
    const ipc: IpcClient = { ...base, stats: async () => stats() };
    renderDialog(ipc);

    expect(await screen.findByTestId("stats-totals")).toHaveTextContent(
      "3 部漫画 · 2 个目录 · 共 3.0 MB · 300 页",
    );
    expect(screen.getByTestId("stats-reading")).toHaveTextContent("已读 1 · 在读 1 · 未读 1 · 收藏 1");
    // 未知分桶与评分分桶都要出现（不能丢数据）
    expect(screen.getByText("未知")).toBeInTheDocument();
    expect(screen.getByText("4.5")).toBeInTheDocument();
    expect(screen.getByTestId("stats-largest")).toHaveTextContent("a.cbz");
    expect(screen.queryByTestId("stats-sampled")).not.toBeInTheDocument();
  });

  it("采样结果会标注「近似统计」", async () => {
    const base = createMockClient();
    const ipc: IpcClient = {
      ...base,
      stats: async () => stats({ sampled: true, sampleStep: 3 }),
    };
    renderDialog(ipc);
    expect(await screen.findByTestId("stats-sampled")).toHaveTextContent("近似统计：分布类数据按 1/3 采样");
  });
});
