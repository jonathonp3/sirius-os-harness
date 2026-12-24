import { useEffect, useState } from "react";
import type { AppInfo } from "./desktop";
import { desktop } from "./desktop";

export function useAppInfo(open: boolean) {
  const [appInfo, setAppInfo] = useState<AppInfo | null>(null);
  useEffect(() => {
    if (!open || appInfo) return;
    const bridge = desktop();
    if (!bridge?.appInfo) return;
    void bridge.appInfo().then(setAppInfo).catch(() => { /* no bridge in a browser */ });
  }, [open, appInfo]);
  return appInfo;
}
