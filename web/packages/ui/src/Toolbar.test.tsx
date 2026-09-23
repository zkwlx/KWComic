import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import { ToolbarButton, ToolbarSeparator } from "./Toolbar";

describe("ToolbarButton", () => {
  it("shows shortcut in the accessible label", () => {
    render(<ToolbarButton shortcut="⌘R">更新库</ToolbarButton>);
    const button = screen.getByRole("button", { name: "更新库 (⌘R)" });
    expect(button).toBeInTheDocument();
    expect(button).toHaveAttribute("title", "更新库 (⌘R)");
  });

  it("fires click handlers and respects disabled", () => {
    const onClick = vi.fn();
    render(
      <ToolbarButton onClick={onClick}>打开</ToolbarButton>,
    );
    fireEvent.click(screen.getByRole("button", { name: "打开" }));
    expect(onClick).toHaveBeenCalledOnce();

    render(
      <ToolbarButton disabled onClick={onClick}>
        禁用项
      </ToolbarButton>,
    );
    fireEvent.click(screen.getByRole("button", { name: "禁用项" }));
    expect(onClick).toHaveBeenCalledOnce();
  });
});

describe("ToolbarSeparator", () => {
  it("is decorative only", () => {
    render(<ToolbarSeparator />);
    expect(screen.getByTestId("toolbar-separator")).toHaveAttribute("aria-hidden", "true");
  });
});
