import { render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { createMockClient } from "@comic-suite/ipc";

import { App } from "./App";

describe("App", () => {
  it("loads app info and ping from the backend", async () => {
    const client = createMockClient({ appName: "Comic Reader", version: "0.1.0" });
    render(<App client={client} />);

    await waitFor(() => {
      expect(screen.getByTestId("app-name")).toHaveTextContent("Comic Reader");
    });
    expect(screen.getByTestId("backend-status")).toHaveTextContent("后端就绪 v0.1.0");
  });

  it("renders the protocol self-check image", () => {
    render(<App client={createMockClient()} />);
    expect(screen.getByTestId("protocol-image")).toHaveAttribute("src", "comic://ping");
  });

  it("reports opened comic in the status bar", async () => {
    const client = createMockClient();
    render(<App client={client} />);

    screen.getByRole("button", { name: "打开示例漫画" }).click();

    await waitFor(() => {
      expect(screen.getByText(/sample\.cbz/)).toBeInTheDocument();
    });
  });

  it("surfaces backend errors", async () => {
    const failing = {
      ...createMockClient(),
      appInfo: async () => {
        throw new Error("backend down");
      },
    };
    render(<App client={failing} />);
    await waitFor(() => {
      expect(screen.getByTestId("backend-status")).toHaveTextContent("后端异常");
    });
  });

  it("reports open-comic failures instead of crashing", async () => {
    const failing = {
      ...createMockClient(),
      openComic: async () => {
        throw new Error("open_comic 尚未实现（M2 交付）");
      },
    };
    render(<App client={failing} />);

    screen.getByRole("button", { name: "打开示例漫画" }).click();

    await waitFor(() => {
      expect(screen.getByTestId("status-message")).toHaveTextContent("open_comic 尚未实现");
    });
  });
});
