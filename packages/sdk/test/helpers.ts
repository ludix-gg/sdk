import { mockIPC } from "@tauri-apps/api/mocks";

type Handler = (cmd: string, args: Record<string, unknown>, send: (message: unknown) => void) => unknown;

/** Mock the IPC layer. `send` pushes a message to the Channel passed as `onEvent`, in order. */
export function mockPlugin(handler: Handler): { calls: { cmd: string; args: Record<string, unknown> }[] } {
  const calls: { cmd: string; args: Record<string, unknown> }[] = [];
  mockIPC(
    async (cmd, payload) => {
      const args = (payload ?? {}) as Record<string, unknown>;
      calls.push({ cmd, args });
      const channel = args.onEvent as { id: number } | undefined;
      let index = 0;
      const send = (message: unknown) => {
        const internals = (globalThis as any).__TAURI_INTERNALS__;
        internals.runCallback(channel!.id, { index: index++, message });
      };
      return handler(cmd, args, send);
    },
    { shouldMockEvents: true },
  );
  return { calls };
}
