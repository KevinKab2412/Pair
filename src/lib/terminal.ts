import { Channel, invoke } from "@tauri-apps/api/core";

type TerminalEvent =
  | { type: "output"; id: number; data: number[] }
  | { type: "busy"; busy: boolean }
  | { type: "exit"; code: number | null }
  | { type: "error"; message: string };

export const terminalApi = {
  open(cols: number, rows: number, receive: (event: TerminalEvent) => void) {
    const onEvent = new Channel<TerminalEvent>(receive);
    return invoke<number>("terminal_open", { cols, rows, onEvent });
  },
  write: (id: number, data: string) => invoke<void>("terminal_write", { id, data }),
  acknowledge: (id: number, bytes: number) => invoke<void>("terminal_ack", { id, bytes }),
  resize: (id: number, cols: number, rows: number) => invoke<void>("terminal_resize", { id, cols, rows }),
  close: (id: number) => invoke<void>("terminal_close", { id }),
};
