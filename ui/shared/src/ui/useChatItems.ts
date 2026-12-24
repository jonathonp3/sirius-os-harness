import { useState } from "react";
import type { ChatItem } from "./chat";

export function useChatItems() {
  const [items, setItems] = useState<ChatItem[]>([]);
  function update(id: string, patch: (item: ChatItem) => ChatItem) {
    setItems((current) => current.map((item) => (item.id === id ? patch(item) : item)));
  }
  return { items, setItems, update };
}
