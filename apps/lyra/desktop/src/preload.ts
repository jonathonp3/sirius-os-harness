import { contextBridge, ipcRenderer } from "electron";

contextBridge.exposeInMainWorld("altairDesktop", {
  restart: () => ipcRenderer.invoke("altair:restart"),
  saveModel: (model: string) => ipcRenderer.invoke("altair:save-model", model),
  checkForUpdates: () => ipcRenderer.invoke("altair:update"),
  fileMenu: (path: string, workspace?: string) => ipcRenderer.invoke("altair:file-menu", path, workspace),
  openPath: (path: string, workspace?: string) => ipcRenderer.invoke("altair:open-path", path, workspace),
});
