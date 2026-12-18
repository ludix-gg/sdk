import "@testing-library/jest-dom/vitest";
import { cleanup, configure } from "@testing-library/react";
import { afterEach } from "vitest";

afterEach(() => cleanup());

// findBy* and waitFor wait 5 s, not testing-library's 1 s: on a busy CI runner a file's first render can take longer
// than 1 s. A missing element still fails, within the 15 s test timeout (vitest.config.ts).
configure({ asyncUtilTimeout: 5000 });

// jsdom lacks a few DOM APIs the Radix primitives touch (schema.test.ts runs in node: skip).
if (typeof Element !== "undefined") {
  class ResizeObserverStub {
    observe() {}
    unobserve() {}
    disconnect() {}
  }
  globalThis.ResizeObserver ??= ResizeObserverStub as unknown as typeof ResizeObserver;
  Element.prototype.hasPointerCapture ??= () => false;
  Element.prototype.releasePointerCapture ??= () => {};
  Element.prototype.scrollIntoView ??= () => {};
}
