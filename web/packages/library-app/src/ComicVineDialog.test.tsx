import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import {
  createMockClient,
  type ComicRowDto,
  type ComicVineApplyRequest,
  type ComicVineIssueDto,
  type ComicVineVolumeDto,
} from "@comic-suite/ipc";

import { ComicVineDialog } from "./ComicVineDialog";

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

const VOLUME: ComicVineVolumeDto = {
  id: 18166,
  name: "Starfall",
  startYear: 2019,
  publisher: "Sky Press",
  countOfIssues: 12,
  description: "",
  coverUrl: "",
};

function issue(id: number, number: string): ComicVineIssueDto {
  return {
    id,
    issueNumber: number,
    title: `Issue ${number}`,
    coverDate: "2021-03-01",
    storeDate: "",
    description: "",
    writers: [],
    pencillers: [],
    characters: [],
    teams: [],
    locations: [],
    storyArcs: [],
    coverUrl: "",
  };
}

describe("ComicVineDialog", () => {
  it("配置 Key → 选卷 → 按序匹配期号并写入（默认只填空）", async () => {
    const applied: ComicVineApplyRequest[] = [];
    const saved: Array<[string, unknown]> = [];
    const base = createMockClient({ libraryComicCount: 2 });
    const ipc = {
      ...base,
      settingsGet: async () => "",
      settingsSet: async (key: string, value: unknown) => {
        saved.push([key, value]);
      },
      comicVineSearchVolumes: async () => [VOLUME],
      comicVineListIssues: async () => [issue(900001, "6"), issue(900002, "7")],
      comicVineApply: async (request: ComicVineApplyRequest) => {
        applied.push(request);
        return 5;
      },
    };
    const onStatus = vi.fn();
    render(
      <ComicVineDialog
        ipc={ipc}
        comics={[comic(1, "a.cbz", "Starfall", "7"), comic(2, "b.cbz", "Starfall", "8")]}
        onClose={() => undefined}
        onStatus={onStatus}
        onApplied={() => undefined}
      />,
    );

    // 第 1 步：Key + 连通性测试（搜索预填关键词）
    fireEvent.change(await screen.findByLabelText("Comic Vine API Key"), {
      target: { value: "test-key" },
    });
    fireEvent.click(screen.getByRole("button", { name: "保存并测试" }));
    await waitFor(() => expect(saved).toContainEqual(["comicVineApiKey", "test-key"]));
    expect(await screen.findByTestId("volume-list")).toHaveTextContent("Starfall");

    // 第 2 步：选卷 → 拉期号
    fireEvent.click(screen.getByRole("button", { name: /Starfall/ }));
    expect(await screen.findByTestId("issue-match-list")).toBeInTheDocument();
    // 第 1 部按期号 7 精确匹配；第 2 部没有 #8 → 按顺序回退到第二期（#7）
    expect(screen.getByLabelText("匹配 a.cbz")).toHaveValue("900002");
    expect(screen.getByLabelText("匹配 b.cbz")).toHaveValue("900002");

    // 第 3 步：写入（默认只填空、下载封面）
    fireEvent.click(screen.getByRole("button", { name: "写入 2 部" }));
    await waitFor(() => expect(applied).toHaveLength(2));
    expect(applied[0]?.overwrite).toBe(false);
    expect(applied[0]?.downloadCover).toBe(true);
    expect(applied[0]?.volume.id).toBe(18166);
    expect(onStatus).toHaveBeenCalledWith("Comic Vine 写入 10 个字段");
  });

  it("Key 无效时报错并停留在配置步骤", async () => {
    const base = createMockClient({ libraryComicCount: 1 });
    const ipc = {
      ...base,
      settingsGet: async () => "",
      settingsSet: async () => undefined,
      comicVineSearchVolumes: async () => {
        throw new Error("API Key 无效或权限不足，请重新输入");
      },
    };
    render(
      <ComicVineDialog
        ipc={ipc}
        comics={[comic(1, "a.cbz", "Starfall", "7")]}
        onClose={() => undefined}
        onStatus={() => undefined}
        onApplied={() => undefined}
      />,
    );

    fireEvent.change(await screen.findByLabelText("Comic Vine API Key"), {
      target: { value: "bad" },
    });
    fireEvent.click(screen.getByRole("button", { name: "保存并测试" }));
    await waitFor(() =>
      expect(screen.getByTestId("comicvine-error")).toHaveTextContent("API Key 无效"),
    );
    expect(screen.getByLabelText("Comic Vine API Key")).toBeInTheDocument();
  });
});
