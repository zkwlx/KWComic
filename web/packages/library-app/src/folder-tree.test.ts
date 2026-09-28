import { describe, expect, it } from "vitest";

import type { FolderNodeDto } from "@comic-suite/ipc";

import { buildFolderRows, folderAncestors, folderPath } from "./folder-tree";

function folder(
  id: number,
  parentId: number,
  name: string,
  path: string,
  overrides: Partial<FolderNodeDto> = {},
): FolderNodeDto {
  return {
    id,
    parentId,
    name,
    path,
    comicCount: 0,
    totalComicCount: 0,
    folderCount: 0,
    ...overrides,
  };
}

const tree: FolderNodeDto[] = [
  folder(1, 0, "连载", "连载", { totalComicCount: 3, folderCount: 2 }),
  folder(2, 1, "第一卷", "连载/第一卷", { comicCount: 2, totalComicCount: 2 }),
  folder(3, 1, "第二卷", "连载/第二卷", { comicCount: 1, totalComicCount: 1 }),
  folder(4, 0, "短篇", "短篇", { comicCount: 5, totalComicCount: 5 }),
];

describe("folder-tree", () => {
  it("hides children of collapsed folders", () => {
    const rows = buildFolderRows(tree, []);
    expect(rows.map((row) => row.node.name)).toEqual(["连载", "短篇"]);
    expect(rows[0]?.hasChildren).toBe(true);
    expect(rows[0]?.expanded).toBe(false);
  });

  it("lists children with depth when expanded", () => {
    const rows = buildFolderRows(tree, [1]);
    expect(rows.map((row) => `${row.depth}:${row.node.name}`)).toEqual([
      "0:连载",
      "1:第一卷",
      "1:第二卷",
      "0:短篇",
    ]);
  });

  it("builds breadcrumb paths and ancestor ids", () => {
    expect(folderPath(tree, 2).map((node) => node.name)).toEqual(["连载", "第一卷"]);
    expect(folderPath(tree, null)).toEqual([]);
    expect(folderAncestors(tree, 2)).toEqual([1]);
    expect(folderAncestors(tree, 4)).toEqual([]);
  });
});
