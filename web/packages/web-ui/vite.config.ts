import react from "@vitejs/plugin-react";
import { defineConfig } from "vitest/config";

export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: { port: 5275, strictPort: true },
  build: { target: "safari15", sourcemap: true },
  test: {
    environment: "jsdom",
    setupFiles: ["../../../web/testing/setup-jest-dom.ts"],
    include: ["src/**/*.test.{ts,tsx}"],
  },
});
