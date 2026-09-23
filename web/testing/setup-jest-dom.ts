import "@testing-library/jest-dom/vitest";
import { cleanup } from "@testing-library/react";
import { afterEach } from "vitest";

// 每个用例后卸载 React 树，避免断言看见上一个用例的 DOM
afterEach(() => {
  cleanup();
});
