import { fileURLToPath } from "node:url";
import { defineConfig } from "vitest/config";

export default defineConfig({
  // Tests run against the SDK sources, so they need no `@ludix/sdk` build.
  resolve: {
    alias: { "@ludix/sdk": fileURLToPath(new URL("../sdk/src/index.ts", import.meta.url)) },
  },
  test: {
    environment: "jsdom",
    include: ["test/**/*.test.{ts,tsx}"],
    setupFiles: ["test/setup.ts"],
    // CI runners (Ludix's Gitea runner runs every job at once) take the first, coldest user-event tests of a file past
    // vitest's default 5 s. A hung test still fails.
    testTimeout: 15_000,
  },
});
