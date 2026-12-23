import type { ReactNode } from "react";
import { Markdown } from "./Markdown";
import { PathLinks } from "./PathLinks";
import { approvalPreview, reasoningSummary } from "./chat";
import type { ApprovalDecision, ChatApproval, ChatItem } from "./chat";
import { findPaths } from "./paths";

export function ChatMessage({
  item,
  assistantName,
  workDetail,
  collapsed,
  onDecide,
  onOpenPath,
  onPathMenu,
  openExternal,
  children,
}: {
  item: ChatItem;
  assistantName: string;
  workDetail: string;
  collapsed: boolean;
  onDecide: (approval: ChatApproval, decision: boolean, mode?: ApprovalDecision) => void;
  onOpenPath?: (path: string) => void;
  onPathMenu?: (path: string) => void;
  openExternal?: (url: string) => void;
  children?: ReactNode;
}) {
  const canOpenPaths = Boolean(onOpenPath && onPathMenu);
  return (
    <article className={`message ${item.role}`}>
      <div className="role">{item.role === "assistant" ? assistantName : item.role}</div>
      {workDetail === "compact" && (item.reasoning || (item.tools?.length ?? 0) > 0) && (
        <div className="work-hidden">Work hidden · {item.tools?.length ?? 0} tool step(s)</div>
      )}
      {workDetail !== "compact" && item.reasoning && (
        <details
          className="work-block reasoning-block"
          open={workDetail === "detailed" || workDetail === "verbose" ? !collapsed : undefined}
        >
          <summary>
            <span className="reasoning-label">Thinking</span>
            {reasoningSummary(item.reasoning) && (
              <span className="reasoning-summary"> · {reasoningSummary(item.reasoning)}</span>
            )}
          </summary>
          <pre className="thinking-terminal">{item.reasoning}</pre>
        </details>
      )}
      {workDetail !== "compact" && (item.tools?.length ?? 0) > 0 && (
        <details
          className="work-block"
          open={workDetail === "detailed" || workDetail === "verbose" ? !collapsed : undefined}
        >
          <summary>
            Work{item.tools?.length ? ` · ${item.tools.length} tool step(s)` : ""}
            {workDetail === "standard" ? " · summary" : ""}
          </summary>
          {item.tools?.map((tool, index) => {
            const text = `${tool.arguments}\n${tool.preview ?? ""}`;
            const paths = canOpenPaths ? findPaths(text) : [];
            return (
              <details className="tool" key={`${tool.name}-${index}`} open={paths.length > 0}>
                <summary>{tool.name}</summary>
                <pre>{tool.arguments}</pre>
                {tool.preview && (
                  <pre
                    className="preview"
                    onContextMenu={onPathMenu ? (event) => {
                      const hit = findPaths(tool.preview ?? "")[0];
                      if (!hit) return;
                      event.preventDefault();
                      onPathMenu(hit.path);
                    } : undefined}
                  >
                    {tool.preview}
                  </pre>
                )}
                {canOpenPaths && (
                  <PathLinks text={text} onOpen={onOpenPath!} onMenu={onPathMenu!} />
                )}
              </details>
            );
          })}
        </details>
      )}
      {item.role === "assistant" ? (
        <>
          <Markdown
            text={item.text || (item.approval ? "Approval required." : "…")}
            onOpenPath={onOpenPath}
            onPathMenu={onPathMenu}
            openExternal={openExternal}
          />
          {canOpenPaths && (
            <PathLinks text={item.text ?? ""} onOpen={onOpenPath!} onMenu={onPathMenu!} />
          )}
        </>
      ) : (
        <>
          <div className="content">{item.text || (item.approval ? "Approval required." : "…")}</div>
          {canOpenPaths && (
            <PathLinks text={item.text ?? ""} onOpen={onOpenPath!} onMenu={onPathMenu!} />
          )}
        </>
      )}
      {item.approval && (
        <div className="approval">
          <strong>{item.approval.name}</strong>
          {item.approval.reason && <p>{item.approval.reason}</p>}
          <pre className="approval-arguments">{approvalPreview(item.approval.arguments)}</pre>
          <div className="actions">
            <button onClick={() => onDecide(item.approval!, false)}>Deny</button>
            <button className="primary" autoFocus onClick={() => onDecide(item.approval!, true, "session")}>Until done</button>
            <button onClick={() => onDecide(item.approval!, true)}>Allow</button>
          </div>
        </div>
      )}
      {children}
    </article>
  );
}
