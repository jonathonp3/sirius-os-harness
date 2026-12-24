import { useEffect } from "react";
import type { ApprovalDecision, ChatApproval, ChatItem } from "./chat";

export function useApprovalShortcuts(
  items: ChatItem[],
  decide: (approval: ChatApproval, decision: boolean, mode?: ApprovalDecision) => void,
) {
  useEffect(() => {
    const pending = items.find((item) => item.approval)?.approval;
    if (!pending) return;
    const onApprovalKey = (event: KeyboardEvent) => {
      const target = event.target as HTMLElement | null;
      if (target && ["INPUT", "TEXTAREA", "SELECT"].includes(target.tagName)) return;
      const key = event.key.toLowerCase();
      if (key === "enter" || key === "a") {
        event.preventDefault();
        void decide(pending, true);
      } else if (key === "d") {
        event.preventDefault();
        void decide(pending, false);
      } else if (key === "u") {
        event.preventDefault();
        void decide(pending, true, "session");
      }
    };
    window.addEventListener("keydown", onApprovalKey);
    return () => window.removeEventListener("keydown", onApprovalKey);
  }, [items]);
}
