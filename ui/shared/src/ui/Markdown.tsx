import { useEffect, useMemo, useRef } from "react";
import { marked } from "marked";
import DOMPurify from "dompurify";
import hljs from "highlight.js";
import "highlight.js/styles/github-dark.css";
import githubLightCss from "highlight.js/styles/github.css?inline";
import { findPaths } from "./paths";

marked.setOptions({ gfm: true, breaks: true });

export function Markdown({ text, onOpenPath, onPathMenu, openExternal }: {
  text: string;
  onOpenPath?: (path: string) => void;
  onPathMenu?: (path: string) => void;
  openExternal?: (url: string) => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const id = "hljs-light-theme";
    const apply = () => {
      const existing = document.getElementById(id);
      if (document.documentElement.dataset.theme === "light") {
        if (existing) return;
        const style = document.createElement("style");
        style.id = id;
        style.textContent = `${githubLightCss}\nhtml[data-theme="light"] .hljs{background:#f6f8fa;color:#24292e;}`;
        document.head.appendChild(style);
      } else {
        existing?.remove();
      }
    };
    apply();
    const observer = new MutationObserver(apply);
    observer.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme"] });
    return () => { observer.disconnect(); document.getElementById(id)?.remove(); };
  }, []);
  // DOMPurify's default URI allowlist drops `file:`, which would strip a local
  // link before the click handler ever saw it. The main process validates the
  // path, so allowing the scheme here is safe.
  const html = useMemo(() => DOMPurify.sanitize(marked.parse(text) as string, {
    ALLOWED_URI_REGEXP: /^(?:(?:https?|file|mailto|tel):|[^a-z]|[a-z+.\-]+(?:[^a-z+.\-:]|$))/i,
  }), [text]);
  useEffect(() => {
    ref.current?.querySelectorAll("pre").forEach((pre) => {
      pre.querySelectorAll("code").forEach((element) => hljs.highlightElement(element as HTMLElement));
      if (pre.querySelector(".code-copy")) return;
      const button = document.createElement("button");
      button.className = "code-copy";
      button.textContent = "Copy";
      button.addEventListener("click", () => {
        const code = pre.querySelector("code")?.textContent ?? "";
        void navigator.clipboard.writeText(code).then(() => {
          button.textContent = "Copied";
          window.setTimeout(() => { button.textContent = "Copy"; }, 1200);
        });
      });
      pre.appendChild(button);
    });
  }, [html]);
  // An inline code span that names a file is the most natural place to click.
  // `marked` renders it as <code>, which has no handler, so tag those spans and
  // delegate the click from the container.
  useEffect(() => {
    const root = ref.current;
    if (!root || !onOpenPath) return;
    root.querySelectorAll("code").forEach((element) => {
      if (element.closest("pre")) return;
      const value = element.textContent ?? "";
      if (!findPaths(value).length) return;
      element.classList.add("path-code");
      element.setAttribute("title", `Open ${value}`);
    });
  }, [html, onOpenPath]);

  function handleClick(event: React.MouseEvent<HTMLDivElement>) {
    // A link opens in the system browser. The Electron main process also
    // guards navigation, but handling it here keeps a plain-browser build
    // behaving the same way and never touches the app window.
    const anchor = (event.target as HTMLElement).closest("a");
    if (anchor) {
      const href = anchor.getAttribute("href") ?? "";
      // http(s) goes to the browser; file:// opens the local file. The main
      // process validates the path before anything is launched.
      if (/^(https?|file):\/\//i.test(href)) {
        event.preventDefault();
        openExternal?.(href);
        return;
      }
    }
    if (!onOpenPath) return;
    const target = (event.target as HTMLElement).closest("code.path-code");
    if (!target) return;
    const value = target.textContent ?? "";
    const hit = findPaths(value)[0];
    if (!hit) return;
    event.preventDefault();
    onOpenPath(hit.path);
  }

  function handleContextMenu(event: React.MouseEvent<HTMLDivElement>) {
    if (!onPathMenu) return;
    const target = (event.target as HTMLElement).closest("code.path-code");
    if (!target) return;
    const hit = findPaths(target.textContent ?? "")[0];
    if (!hit) return;
    event.preventDefault();
    onPathMenu(hit.path);
  }

  return (
    <div
      ref={ref}
      className="markdown"
      onClick={handleClick}
      onContextMenu={handleContextMenu}
      dangerouslySetInnerHTML={{ __html: html }}
    />
  );
}
