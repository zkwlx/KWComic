import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { createMockClient, type IpcClient } from "@comic-suite/ipc";

import { App } from "./App";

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

  it("renders comics from the library with covers", async () => {
    const base = createMockClient();
    const client: IpcClient = {
      ...base,
      libraryInfo: async () => ({
        name: "测试库",
        rootPath: "/comics",
        comicCount: 1,
        folderCount: 0,
      }),
      libraryComics: async () => [
        { id: 7, fileName: "第一本.cbz", path: "第一本.cbz", pageCount: 12, hasCover: true },
      ],
    };
    render(<App client={client} />);

    await waitFor(() => {
      expect(screen.getByTestId("library-name")).toHaveTextContent("测试库");
    });
    const card = await screen.findByTestId("comic-card");
    expect(card).toHaveTextContent("第一本.cbz");
    expect(screen.getByAltText("第一本.cbz")).toHaveAttribute("src", "cover://thumb/7");
    expect(screen.getByText("12 页")).toBeInTheDocument();
  });

  it("opens a comic in the reader on double click", async () => {
    const base = createMockClient();
    const opened: string[] = [];
    const client: IpcClient = {
      ...base,
      libraryComics: async () => [
        { id: 1, fileName: "a.cbz", path: "a.cbz", pageCount: 3, hasCover: false },
      ],
      libraryInfo: async () => ({ name: "x", rootPath: "/x", comicCount: 1, folderCount: 0 }),
      openInReader: async (path) => {
        opened.push(path);
      },
    };
    render(<App client={client} />);

    const card = await screen.findByTestId("comic-card");
    fireEvent.doubleClick(card);
    await waitFor(() => {
      expect(opened).toEqual(["a.cbz"]);
    });
  });

  it("filters comics by file name", async () => {
    const base = createMockClient();
    const client: IpcClient = {
      ...base,
      libraryInfo: async () => ({ name: "x", rootPath: "/x", comicCount: 2, folderCount: 0 }),
      libraryComics: async () => [
        { id: 1, fileName: "alpha.cbz", path: "alpha.cbz", pageCount: 1, hasCover: false },
        { id: 2, fileName: "beta.cbz", path: "beta.cbz", pageCount: 1, hasCover: false },
      ],
    };
    render(<App client={client} />);
    await screen.findAllByTestId("comic-card");

    fireEvent.change(screen.getByLabelText("搜索漫画"), { target: { value: "beta" } });

    await waitFor(() => {
      expect(screen.getAllByTestId("comic-card")).toHaveLength(1);
    });
    expect(screen.getAllByTestId("comic-card")[0]).toHaveTextContent("beta.cbz");
  });
});
