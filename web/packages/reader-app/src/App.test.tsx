import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { createMockClient, type IpcClient } from "@comic-suite/ipc";

import { App } from "./App";

async function openFixture(): Promise<void> {
  const input = screen.getByLabelText("漫画路径");
  fireEvent.change(input, { target: { value: "/comics/book.cbz" } });
  fireEvent.keyDown(input, { key: "Enter" });
  await waitFor(() => {
    expect(screen.getByTestId("spread-label")).toHaveTextContent("第 1 页");
  });
}

describe("Reader App", () => {
  it("opens a comic and shows the first spread of the default double-page layout", async () => {
    render(<App client={createMockClient({ pageCount: 6 })} />);
    await openFixture();

    const image = screen.getByTestId("page-image");
    expect(image.getAttribute("src")).toContain("comic://page/");
    expect(screen.getByTestId("status-message")).toHaveTextContent("已打开《book.cbz》");
  });

  it("turns to the next spread with the right arrow key", async () => {
    render(<App client={createMockClient({ pageCount: 6 })} />);
    await openFixture();

    fireEvent.keyDown(window, { key: "ArrowRight" });
    await waitFor(() => {
      expect(screen.getByTestId("spread-label")).toHaveTextContent("第 2–3 页");
    });
    expect(screen.getByTestId("page-image").getAttribute("src")).toContain("comic://spread/");

    fireEvent.keyDown(window, { key: "ArrowLeft" });
    await waitFor(() => {
      expect(screen.getByTestId("spread-label")).toHaveTextContent("第 1 页");
    });
  });

  it("persists progress after turning a page", async () => {
    const base = createMockClient({ pageCount: 6 });
    const progress: number[] = [];
    const client: IpcClient = {
      ...base,
      setProgress: async (sessionId, page, read) => {
        progress.push(page);
        return base.setProgress(sessionId, page, read);
      },
    };
    render(<App client={client} />);
    await openFixture();

    fireEvent.keyDown(window, { key: "ArrowRight" });

    await waitFor(
      () => {
        expect(progress).toContain(2);
      },
      { timeout: 2500 },
    );
  });

  it("toggles between double and single page", async () => {
    render(<App client={createMockClient({ pageCount: 6 })} />);
    await openFixture();

    fireEvent.click(screen.getByRole("button", { name: /切到单页/ }));
    await waitFor(() => {
      expect(screen.getByTestId("page-image").getAttribute("src")).toContain("comic://page/");
    });
    expect(screen.getByRole("button", { name: /切到双页/ })).toBeInTheDocument();
  });

  it("sets a bookmark with the 1 key", async () => {
    render(<App client={createMockClient({ pageCount: 6 })} />);
    await openFixture();

    fireEvent.keyDown(window, { key: "1" });
    await waitFor(() => {
      expect(screen.getByTestId("status-message")).toHaveTextContent("已设置书签 1");
    });
  });

  it("reports open failures without crashing", async () => {
    const base = createMockClient();
    const client: IpcClient = {
      ...base,
      openComic: async () => {
        throw new Error("文件不存在");
      },
    };
    render(<App client={client} />);

    const input = screen.getByLabelText("漫画路径");
    fireEvent.change(input, { target: { value: "/comics/missing.cbz" } });
    fireEvent.keyDown(input, { key: "Enter" });

    await waitFor(() => {
      expect(screen.getByTestId("reader-error")).toHaveTextContent("文件不存在");
    });
  });

  it("explains that the file dialog is desktop-only in browser mode", async () => {
    render(<App client={createMockClient()} />);
    fireEvent.click(screen.getByRole("button", { name: "选择文件…" }));
    await waitFor(() => {
      expect(screen.getByTestId("reader-error")).toHaveTextContent("仅在桌面应用中可用");
    });
  });

  it("changes zoom with the +/- keys and shows the percentage", async () => {
    render(<App client={createMockClient({ pageCount: 6 })} />);
    await openFixture();
    expect(screen.getByTestId("zoom-label")).toHaveTextContent("100%");

    fireEvent.keyDown(window, { key: "+" });
    await waitFor(() => {
      expect(screen.getByTestId("zoom-label")).toHaveTextContent("125%");
    });

    fireEvent.keyDown(window, { key: "-" });
    fireEvent.keyDown(window, { key: "-" });
    await waitFor(() => {
      expect(screen.getByTestId("zoom-label")).toHaveTextContent("75%");
    });
  });

  it("switches theme and fit mode from the toolbar", async () => {
    render(<App client={createMockClient({ pageCount: 6 })} />);
    await openFixture();

    fireEvent.click(screen.getByRole("button", { name: /适配：contain/ }));
    await waitFor(() => {
      expect(screen.getByRole("button", { name: /适配：width/ })).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("button", { name: /主题：dark/ }));
    await waitFor(() => {
      expect(screen.getByRole("button", { name: /主题：paper/ })).toBeInTheDocument();
    });
    expect(document.documentElement.dataset["theme"]).toBe("light");
  });
});
