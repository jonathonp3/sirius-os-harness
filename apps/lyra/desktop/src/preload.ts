import { contextBridge, ipcRenderer } from "electron";

contextBridge.exposeInMainWorld("altairDesktop", {
  restart: () => ipcRenderer.invoke("altair:restart"),
  saveModel: (model: string) => ipcRenderer.invoke("altair:save-model", model),
  checkForUpdates: () => ipcRenderer.invoke("altair:update"),
  fileMenu: (path: string, workspace?: string) => ipcRenderer.invoke("altair:file-menu", path, workspace),
  openPath: (path: string, workspace?: string) => ipcRenderer.invoke("altair:open-path", path, workspace),
  listThemes: () => ipcRenderer.invoke("altair:list-themes"),
  readTheme: (id: string) => ipcRenderer.invoke("altair:read-theme", id),
  openExternal: (url: string) => ipcRenderer.invoke("altair:open-external", url),
  pickFolder: () => ipcRenderer.invoke("altair:pick-folder"),
  pickFile: () => ipcRenderer.invoke("altair:pick-file"),
  getTunables: () => ipcRenderer.invoke("altair:get-tunables"),
  saveTunables: (value: unknown) => ipcRenderer.invoke("altair:save-tunables", value),
  appInfo: () => ipcRenderer.invoke("altair:app-info"),
  copyText: (text: string) => ipcRenderer.invoke("altair:copy-text", text),
});
