import type { HarnessEvent } from "./types";

export async function readSse(
  response: Response,
  onEvent: (event: HarnessEvent) => void,
): Promise<void> {
  if (!response.body) throw new Error("response has no body");
  const reader = response.body.getReader();
  const decoder = new TextDecoder();
  let buffer = "";
  for (;;) {
    const { value, done } = await reader.read();
    buffer += decoder.decode(value ?? new Uint8Array(), { stream: !done });
    const blocks = buffer.split("\n\n");
    buffer = blocks.pop() ?? "";
    for (const block of blocks) {
      let event = "message";
      const data: string[] = [];
      for (const line of block.split("\n")) {
        if (line.startsWith("event:")) event = line.slice(6).trim();
        if (line.startsWith("data:")) data.push(line.slice(5).trim());
      }
      if (!data.length) continue;
      try {
        const payload = JSON.parse(data.join("\n")) as Record<string, unknown>;
        onEvent({ type: event, ...payload } as HarnessEvent);
      } catch {
        onEvent({ type: "error", message: "invalid event payload" });
      }
    }
    if (done) break;
  }
}
