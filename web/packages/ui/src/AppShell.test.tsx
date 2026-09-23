import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { AppShell } from "./AppShell";

describe("AppShell", () => {
  it("renders toolbar, sidebar, content, inspector and status bar", () => {
    render(
      <AppShell
        toolbar={<span>工具栏</span>}
        sidebar={<span>侧边栏</span>}
        inspector={<span>信息面板</span>}
        statusBar={<span>状态条</span>}
      >
        <span>内容区</span>
      </AppShell>,
    );

    expect(screen.getByTestId("app-shell")).toBeInTheDocument();
    for (const text of ["工具栏", "侧边栏", "信息面板", "状态条", "内容区"]) {
      expect(screen.getByText(text)).toBeInTheDocument();
    }
  });

  it("omits optional regions when not provided", () => {
    render(
      <AppShell>
        <span>只有内容</span>
      </AppShell>,
    );
    expect(screen.queryByRole("banner")).not.toBeInTheDocument();
    expect(screen.queryByRole("contentinfo")).not.toBeInTheDocument();
    expect(screen.getByRole("main")).toBeInTheDocument();
  });
});
