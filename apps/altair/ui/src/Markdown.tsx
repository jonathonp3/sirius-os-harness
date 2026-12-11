import { useEffect, useMemo, useRef } from "react";
import { marked } from "marked";
import DOMPurify from "dompurify";
import hljs from "highlight.js";
import "highlight.js/styles/github-dark.css";
import githubLightCss from "highlight.js/styles/github.css?inline";
import { openExternal } from "./desktop";

marked.setOptions({ gfm: true, breaks: true });

export function Markdown({ text }: { text: string }) {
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
  // A link in a reply must open in the system browser. The Electron main
  // process also guards navigation, but handling it here means a plain-browser
  // build behaves the same way and the app window is never touched.
  function handleClick(event: React.MouseEvent<HTMLDivElement>) {
    const anchor = (event.target as HTMLElement).closest("a");
    if (!anchor) return;
    const href = anchor.getAttribute("href") ?? "";
    // http(s) goes to the browser; file:// opens the local file. The main
    // process validates the path before anything is launched.
    if (!/^(https?|file):\/\//i.test(href)) return;
    event.preventDefault();
    openExternal(href);
  }

  return (
    <div
      ref={ref}
      className="markdown"
      onClick={handleClick}
      dangerouslySetInnerHTML={{ __html: html }}
    />
  );
}
