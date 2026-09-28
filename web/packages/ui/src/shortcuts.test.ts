import { describe, expect, it } from "vitest";

import {
  bindingFromEvent,
  bindingIndex,
  findConflicts,
  formatBinding,
  isReservedBinding,
  parseBinding,
  parseShortcutMap,
  resetBinding,
  resolveBinding,
  serializeShortcutMap,
  type ShortcutAction,
} from "./shortcuts";

const ACTIONS: readonly ShortcutAction[] = [
  { id: "pageNext", label: "下一页", group: "翻页", defaultBinding: "→" },
  { id: "savePage", label: "保存当前页", group: "文件", defaultBinding: "⌘S" },
  { id: "exportRange", label: "导出页码范围…", group: "文件", defaultBinding: "⇧⌘S" },
];

describe("shortcut model", () => {
  it("按固定修饰键顺序格式化与解析", () => {
    expect(formatBinding({ key: "S", ctrl: false, alt: false, shift: true, meta: true })).toBe(
      "⇧⌘S",
    );
    const parsed = parseBinding("⌥⇧⌘S");
    expect(parsed).toEqual({ key: "S", ctrl: false, alt: true, shift: true, meta: true });
    expect(parseBinding("⌘")).toBeNull();
    expect(parseBinding("")).toBeNull();
  });

  it("从键盘事件录制键位", () => {
    expect(
      bindingFromEvent({ key: "s", ctrlKey: false, altKey: false, shiftKey: true, metaKey: true }),
    ).toBe("⇧⌘S");
    expect(
      bindingFromEvent({ key: " ", ctrlKey: false, altKey: false, shiftKey: false, metaKey: false }),
    ).toBe("Space");
    expect(
      bindingFromEvent({
        key: "ArrowRight",
        ctrlKey: false,
        altKey: false,
        shiftKey: false,
        metaKey: false,
      }),
    ).toBe("→");
    expect(
      bindingFromEvent({
        key: "Meta",
        ctrlKey: false,
        altKey: false,
        shiftKey: false,
        metaKey: true,
      }),
    ).toBeNull();
  });

  it("识别系统保留键位", () => {
    expect(isReservedBinding("⌘Q")).toBe(true);
    expect(isReservedBinding("⌃↑")).toBe(true);
    expect(isReservedBinding("⌘S")).toBe(false);
  });

  it("冲突检测覆盖默认值与覆盖值", () => {
    const map = { pageNext: "⌘S" };
    // pageNext 占用 ⌘S 后与 savePage 冲突；⇧⌘S 仍被 exportRange 占用
    expect(findConflicts(ACTIONS, {}, "pageNext", "⌘S")).toEqual(["savePage"]);
    expect(findConflicts(ACTIONS, map, "pageNext", "⇧⌘S")).toEqual(["exportRange"]);
    expect(findConflicts(ACTIONS, {}, "savePage", "⌘S")).toEqual([]);
    expect(findConflicts(ACTIONS, {}, "savePage", "⇧⌘S")).toEqual(["exportRange"]);
  });

  it("解析与序列化只保留覆盖项", () => {
    const map = { pageNext: "⌘S", unknownAction: "⌘U", savePage: "bad modifier" };
    const parsed = parseShortcutMap(JSON.stringify(map), ACTIONS);
    expect(parsed.map).toEqual({ pageNext: "⌘S" });
    expect(parsed.rejected.sort()).toEqual(["savePage", "unknownAction"]);

    expect(parseShortcutMap("not json", ACTIONS).rejected).toEqual(["not json"]);
    expect(parseShortcutMap("", ACTIONS).map).toEqual({});
    expect(serializeShortcutMap(ACTIONS, { pageNext: "→" })).toBe("{}");
    expect(serializeShortcutMap(ACTIONS, { pageNext: "⌘J" })).toBe('{"pageNext":"⌘J"}');
  });

  it("恢复默认会删除覆盖项", () => {
    const next = resetBinding({ pageNext: "⌘J", savePage: "⌘K" }, "pageNext");
    expect(next).toEqual({ savePage: "⌘K" });
    expect(resolveBinding(ACTIONS[0] as ShortcutAction, next)).toBe("→");
  });

  it("反查表用规范形式匹配，大小写与顺序无关", () => {
    const index = bindingIndex(ACTIONS, { savePage: "⌘⇧S" });
    expect(index["⇧⌘S"]).toBe("savePage");
    expect(index["→"]).toBe("pageNext");
  });
});
