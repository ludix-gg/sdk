import { defineConfig } from "vitest/config";

export default defineConfig({
  test: {
    environment: "node",
    setupFiles: ["./test/setup.ts"],
    include: ["test/**/*.test.ts"],
    // As launcher-kit's: a busy CI runner can take a test past vitest's default 5 s. A hung test still fails.
    testTimeout: 60_000,
  },
});
