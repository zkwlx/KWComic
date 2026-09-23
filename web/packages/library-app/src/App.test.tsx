import { render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { createMockClient } from "@comic-suite/ipc";

import { App } from "./App";

describe("App (library)", () => {
  it("loads backend info and shows empty-library guidance", async () => {
    render(<App client={createMockClient({ appName: "Comic Library" })} />);
    await waitFor(() => {
      expect(screen.getByTestId("app-name")).toHaveTextContent("Comic Library");
    });
    expect(screen.getByText("还没有库")).toBeInTheDocument();
    expect(screen.getByTestId("backend-status")).toHaveTextContent("后端就绪");
  });

  it("marks not-yet-implemented actions as disabled", () => {
    render(<App client={createMockClient()} />);
    expect(screen.getByRole("button", { name: "创建库（M3）" })).toBeDisabled();
  });
});
