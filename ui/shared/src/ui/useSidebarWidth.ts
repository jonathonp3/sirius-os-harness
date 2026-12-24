import { useEffect, useState } from "react";
import type { PointerEvent as ReactPointerEvent } from "react";

export function useSidebarWidth() {
  const [sidebarWidth, setSidebarWidth] = useState(
    () => Number(localStorage.getItem("altair-sidebar-width")) || 300,
  );
  useEffect(() => {
    localStorage.setItem("altair-sidebar-width", String(sidebarWidth));
  }, [sidebarWidth]);
  function startSidebarResize(event: ReactPointerEvent<HTMLDivElement>) {
    event.preventDefault();
    const startX = event.clientX;
    const startWidth = sidebarWidth;
    const move = (moveEvent: PointerEvent) => {
      setSidebarWidth(Math.max(220, Math.min(680, startWidth + moveEvent.clientX - startX)));
    };
    const up = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  }
  return { sidebarWidth, startSidebarResize };
}
