import { useEffect, useMemo, useRef } from "react";
import { marked } from "marked";
import DOMPurify from "dompurify";
import hljs from "highlight.js";
import "highlight.js/styles/github-dark.css";
// @ts-expect-error Vite inline CSS import
import githubLightCss from "highlight.js/styles/github.css?inline";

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
  const html = useMemo(() => DOMPurify.sanitize(marked.parse(text) as string), [text]);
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
  return <div ref={ref} className="markdown" dangerouslySetInnerHTML={{ __html: html }} />;
}
