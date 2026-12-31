import react from "@vitejs/plugin-react";
import { defineConfig } from "vitest/config";

export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: { port: 1420, strictPort: true, host: "127.0.0.1", watch: { ignored: ["**/target/**", "**/src-tauri/**", "**/crates/**"] } },
  build: { target: "chrome120", chunkSizeWarningLimit: 1200 },
  test: { include: ["src/**/*.test.ts"] },
});
