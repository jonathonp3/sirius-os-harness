import { contextBridge, ipcRenderer } from "electron";

contextBridge.exposeInMainWorld("altairDesktop", {
  restart: () => ipcRenderer.invoke("altair:restart"),
  saveModel: (model: string) => ipcRenderer.invoke("altair:save-model", model),
  checkForUpdates: () => ipcRenderer.invoke("altair:update"),
  fileMenu: (path: string) => ipcRenderer.invoke("altair:file-menu", path),
});
