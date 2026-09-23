import { render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import { ProgressBar } from "./ProgressBar";

describe("ProgressBar", () => {
  it("clamps percent into 0..100", () => {
    render(<ProgressBar percent={153} label="扫描中" />);
    expect(screen.getByRole("progressbar")).toHaveAttribute("aria-valuenow", "100");
  });

  it("shows cancel button only when cancellable", () => {
    const onCancel = vi.fn();
    const { rerender } = render(<ProgressBar percent={10} />);
    expect(screen.queryByRole("button")).not.toBeInTheDocument();

    rerender(<ProgressBar percent={10} onCancel={onCancel} />);
    screen.getByRole("button", { name: "取消" }).click();
    expect(onCancel).toHaveBeenCalledOnce();
  });
});
