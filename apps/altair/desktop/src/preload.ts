import { contextBridge, ipcRenderer } from "electron";

contextBridge.exposeInMainWorld("altairDesktop", {
  restart: () => ipcRenderer.invoke("altair:restart"),
});
