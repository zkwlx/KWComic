import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import { createMockClient, type ComicRowDto, type IpcClient } from "@comic-suite/ipc";

import { App } from "./App";

function row(overrides: Partial<ComicRowDto> & { id: number; fileName: string }): ComicRowDto {
  return {
    path: overrides.fileName,
    pageCount: 10,
    hasCover: false,
    title: "",
    series: "",
    number: "",
    writer: "",
    publisher: "",
    year: null,
    read: false,
    currentPage: 1,
    rating: 0,
    coverPage: 1,
    missing: false,
    ...overrides,
  };
}

function clientWith(rows: ComicRowDto[], onOpen?: (path: string) => void): IpcClient {
  const base = createMockClient();
  return {
    ...base,
    libraryInfo: async () => ({
      name: "测试库",
      rootPath: "/comics",
      comicCount: rows.length,
      folderCount: 0,
    }),
    libraryComics: async () => rows,
    librarySearch: async () => rows,
    openInReader: async (path) => {
      onOpen?.(path);
    },
  };
}

describe("App (library)", () => {
  it("shows the empty state and backend info when no library exists", async () => {
    render(<App client={createMockClient({ appName: "Comic Library" })} />);
    await waitFor(() => {
      expect(screen.getByTestId("app-name")).toHaveTextContent("Comic Library");
    });
    expect(screen.getByText("还没有库")).toBeInTheDocument();
    expect(screen.getByTestId("backend-status")).toHaveTextContent("后端就绪");
    expect(screen.getByRole("button", { name: "创建库" })).toBeEnabled();
  });

  it("renders comics with metadata and covers", async () => {
    const rows = [
      row({
        id: 7,
        fileName: "第一本.cbz",
        hasCover: true,
        series: "星落纪年",
        number: "7",
        writer: "张三",
        pageCount: 12,
      }),
    ];
    render(<App client={clientWith(rows)} />);

    await waitFor(() => {
      expect(screen.getByTestId("library-name")).toHaveTextContent("测试库");
    });
    const card = await screen.findByTestId("comic-card");
    expect(card).toHaveTextContent("星落纪年 #7");
    expect(card).toHaveTextContent("张三");
    expect(screen.getByAltText("第一本.cbz")).toHaveAttribute("src", "cover://thumb/7");
  });

  it("falls back to file name when metadata is missing", async () => {
    render(<App client={clientWith([row({ id: 1, fileName: "plain.cbz" })])} />);
    const card = await screen.findByTestId("comic-card");
    expect(card).toHaveTextContent("plain.cbz");
  });

  it("opens a comic in the reader on double click", async () => {
    const opened: string[] = [];
    render(
      <App
        client={clientWith([row({ id: 1, fileName: "a.cbz" })], (path) => opened.push(path))}
      />,
    );

    fireEvent.doubleClick(await screen.findByTestId("comic-card"));
    await waitFor(() => {
      expect(opened).toEqual(["a.cbz"]);
    });
  });

  it("batch-marks selected comics as read", async () => {
    const base = createMockClient();
    const readCalls: Array<[number, boolean]> = [];
    const rows = [row({ id: 1, fileName: "a.cbz" }), row({ id: 2, fileName: "b.cbz" })];
    const client: IpcClient = {
      ...base,
      libraryInfo: async () => ({ name: "x", rootPath: "/x", comicCount: 2, folderCount: 0 }),
      libraryComics: async () => rows,
      librarySearch: async () => rows,
      setRead: async (comicId, read) => {
        readCalls.push([comicId, read]);
      },
    };
    render(<App client={client} />);
    await screen.findAllByTestId("comic-card");

    fireEvent.click(screen.getByLabelText("选择 a.cbz"));
    fireEvent.click(screen.getByLabelText("选择 b.cbz"));
    expect(screen.getByTestId("batch-bar")).toHaveTextContent("已选 2 部");

    fireEvent.click(screen.getByRole("button", { name: "标记已读" }));

    await waitFor(() => {
      expect(readCalls).toEqual([
        [1, true],
        [2, true],
      ]);
    });
  });

  it("batch-assigns a label to selected comics", async () => {
    const base = createMockClient();
    const labelCalls: Array<[number, number]> = [];
    const rows = [row({ id: 5, fileName: "c.cbz" })];
    const client: IpcClient = {
      ...base,
      libraryInfo: async () => ({ name: "x", rootPath: "/x", comicCount: 1, folderCount: 0 }),
      libraryComics: async () => rows,
      librarySearch: async () => rows,
      labels: async () => [{ id: 9, name: "待重读", color: "#2F6FEB", comicCount: 0 }],
      setLabel: async (comicId, labelId) => {
        labelCalls.push([comicId, labelId]);
      },
    };
    render(<App client={client} />);
    await screen.findAllByTestId("comic-card");
    fireEvent.click(screen.getByLabelText("选择 c.cbz"));
    // 标签列表是异步加载的：等选项出现再选择，避免 select 值为空导致不触发
    await screen.findByRole("option", { name: "待重读" });

    fireEvent.change(screen.getByLabelText("批量打标签"), { target: { value: "9" } });

    await waitFor(() => {
      expect(labelCalls).toEqual([[5, 9]]);
    });
  });

  it("opens a context menu and removes a comic from the library only", async () => {
    const base = createMockClient();
    const removals: Array<[number, boolean]> = [];
    const rows = [row({ id: 3, fileName: "menu.cbz" })];
    const client: IpcClient = {
      ...base,
      libraryInfo: async () => ({ name: "x", rootPath: "/x", comicCount: 1, folderCount: 0 }),
      libraryComics: async () => rows,
      librarySearch: async () => rows,
      removeComic: async (comicId, deleteFile) => {
        removals.push([comicId, deleteFile]);
      },
    };
    const confirmSpy = vi.spyOn(window, "confirm").mockReturnValue(true);
    render(<App client={client} />);
    const card = await screen.findByTestId("comic-card");

    fireEvent.contextMenu(card);
    expect(screen.getByTestId("comic-menu")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "从库中移除…" }));

    await waitFor(() => {
      expect(removals).toEqual([[3, false]]);
    });
    confirmSpy.mockRestore();
  });

  it("batch-deletes selected comics into the trash after confirmation", async () => {
    const base = createMockClient();
    const calls: Array<[number[], boolean]> = [];
    const rows = [row({ id: 11, fileName: "x.cbz" }), row({ id: 12, fileName: "y.cbz" })];
    const client: IpcClient = {
      ...base,
      libraryInfo: async () => ({ name: "x", rootPath: "/x", comicCount: 2, folderCount: 0 }),
      libraryComics: async () => rows,
      librarySearch: async () => rows,
      deleteMany: async (comicIds, deleteFile) => {
        calls.push([comicIds, deleteFile]);
        return comicIds.length;
      },
    };
    const confirmSpy = vi.spyOn(window, "confirm").mockReturnValue(true);
    render(<App client={client} />);
    await screen.findAllByTestId("comic-card");

    fireEvent.click(screen.getByLabelText("选择 x.cbz"));
    fireEvent.click(screen.getByLabelText("选择 y.cbz"));
    fireEvent.click(screen.getByRole("button", { name: "移入废纸篓…" }));

    await waitFor(() => {
      expect(calls).toEqual([[[11, 12], true]]);
    });
    confirmSpy.mockRestore();
  });

  it("asks the backend for sorted results when a sort key is chosen", async () => {
    const base = createMockClient();
    const searched: string[] = [];
    const client: IpcClient = {
      ...base,
      libraryInfo: async () => ({ name: "x", rootPath: "/x", comicCount: 1, folderCount: 0 }),
      libraryComics: async () => [row({ id: 1, fileName: "a.cbz" })],
      librarySearch: async (request) => {
        searched.push(`${request.query}|${request.sort}`);
        return [row({ id: 1, fileName: "a.cbz" })];
      },
    };
    render(<App client={client} />);
    await screen.findByTestId("comic-card");

    fireEvent.click(screen.getByRole("button", { name: "系列" }));

    await waitFor(() => {
      expect(searched).toContain("|series");
    });
  });
});
