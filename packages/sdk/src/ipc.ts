import { Channel, invoke } from "@tauri-apps/api/core";
import { toLudixError } from "./error.js";

/** `invoke` a command of the `ludix` plugin, mapping rejections to `LudixError`. */
export async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(`plugin:ludix|${command}`, args);
  } catch (e) {
    throw toLudixError(e);
  }
}

/** Like `call`, with a channel passed as `onEvent` that forwards each message to `onMessage`. */
export function callWithChannel<T, M>(
  command: string,
  args: Record<string, unknown>,
  onMessage?: (m: M) => void,
): Promise<T> {
  const onEvent = new Channel<M>();
  if (onMessage) onEvent.onmessage = onMessage;
  return call<T>(command, { ...args, onEvent });
}
