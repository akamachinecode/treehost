import { defineConfig } from "@playwright/test";

// UI tests against the real service (target/debug/portplane) and a small
// monorepo made in a temporary folder. `cargo build` and `pnpm build` first.
export default defineConfig({
  testDir: "e2e",
  timeout: 90_000,
  workers: 1,
  reporter: [["list"]],
  use: {
    viewport: { width: 1280, height: 820 },
    colorScheme: "light",
  },
});
