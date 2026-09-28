import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vitest/config";

export default defineConfig({
  plugins: [react(), tailwindcss()],
  clearScreen: false,
  server: {
    port: 5273,
    strictPort: true,
  },
  envPrefix: ["VITE_", "TAURI_"],
  build: {
    target: "safari15",
    sourcemap: true,
  },
  test: {
    environment: "jsdom",
    setupFiles: ["../../../web/testing/setup-jest-dom.ts"],
    include: ["src/**/*.test.{ts,tsx}"],
  },
});
