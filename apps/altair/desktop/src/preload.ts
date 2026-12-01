import { contextBridge, ipcRenderer } from "electron";

contextBridge.exposeInMainWorld("altairDesktop", {
  restart: () => ipcRenderer.invoke("altair:restart"),
  checkForUpdates: () => ipcRenderer.invoke("altair:update"),
});
