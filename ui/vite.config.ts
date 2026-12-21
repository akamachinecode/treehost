import { defineConfig } from "vitest/config";
import react from "@vitejs/plugin-react";

// The service embeds the build from ui/dist (crates/service/src/api.rs) and
// serves it at http://127.0.0.1:17480 and https://portplane.localhost.
export default defineConfig({
  plugins: [react()],
  build: {
    outDir: "dist",
    emptyOutDir: true,
  },
  test: {
    environment: "node",
    include: ["src/**/*.test.ts"],
  },
});
