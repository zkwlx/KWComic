import { defineConfig } from "vitest/config";

export default defineConfig({
  test: {
    environment: "jsdom",
    setupFiles: ["../../testing/setup-jest-dom.ts"],
    include: ["src/**/*.test.{ts,tsx}"],
  },
});
