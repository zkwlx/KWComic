import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import { ShortcutEditor } from "./ShortcutEditor";
import type { ShortcutAction } from "./shortcuts";

const ACTIONS: readonly ShortcutAction[] = [
  { id: "pageNext", label: "下一页", group: "翻页", defaultBinding: "→" },
  { id: "savePage", label: "保存当前页", group: "文件", defaultBinding: "⌘S" },
];

describe("ShortcutEditor", () => {
  it("点击键位后录制新组合键", () => {
    const onSave = vi.fn();
    render(
      <ShortcutEditor actions={ACTIONS} value={{}} onSave={onSave} onClose={() => undefined} />,
    );

    fireEvent.click(screen.getByLabelText("下一页 键位"));
    fireEvent.keyDown(window, { key: "j", metaKey: true });
    expect(screen.getByTestId("binding-pageNext")).toHaveTextContent("⌘J");

    fireEvent.click(screen.getByRole("button", { name: "保存" }));
    expect(onSave).toHaveBeenCalledWith({ pageNext: "⌘J" });
  });

  it("冲突时阻止保存并提示冲突对象", () => {
    const onSave = vi.fn();
    render(
      <ShortcutEditor actions={ACTIONS} value={{}} onSave={onSave} onClose={() => undefined} />,
    );

    fireEvent.click(screen.getByLabelText("下一页 键位"));
    fireEvent.keyDown(window, { key: "s", metaKey: true });
    expect(screen.getByTestId("conflict-pageNext")).toHaveTextContent("与「保存当前页」冲突");
    expect(screen.getByRole("button", { name: "保存" })).toBeDisabled();
    expect(onSave).not.toHaveBeenCalled();
  });

  it("拒绝系统保留键位并提示", () => {
    render(
      <ShortcutEditor actions={ACTIONS} value={{}} onSave={() => undefined} onClose={() => undefined} />,
    );

    fireEvent.click(screen.getByLabelText("下一页 键位"));
    fireEvent.keyDown(window, { key: "q", metaKey: true });
    expect(screen.getByTestId("shortcut-problem")).toHaveTextContent("由系统保留");
    // 保留键位不写入，继续录制下一个键位
    fireEvent.keyDown(window, { key: "j", metaKey: true });
    expect(screen.getByTestId("binding-pageNext")).toHaveTextContent("⌘J");
    expect(screen.queryByTestId("shortcut-problem")).not.toBeInTheDocument();
  });

  it("恢复默认会清掉该动作的覆盖项", () => {
    const onSave = vi.fn();
    render(
      <ShortcutEditor
        actions={ACTIONS}
        value={{ pageNext: "⌘J" }}
        onSave={onSave}
        onClose={() => undefined}
      />,
    );

    fireEvent.click(screen.getAllByRole("button", { name: "恢复默认" })[0] as HTMLElement);
    expect(screen.getByTestId("binding-pageNext")).toHaveTextContent("→");
    fireEvent.click(screen.getByRole("button", { name: "保存" }));
    expect(onSave).toHaveBeenCalledWith({});
  });
});
