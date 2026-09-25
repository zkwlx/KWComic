import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it } from "vitest";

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
