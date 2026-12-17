export type ToolEntry = {
  name: string;
  arguments: string;
  preview?: string;
};

export function ToolPanel({
  open,
  tools,
  onClose,
}: {
  open: boolean;
  tools: ToolEntry[];
  onClose: () => void;
}) {
  if (!open) return null;
  return (
    <div className="tools-scrim" onClick={onClose}>
      <aside className="tools-panel" onClick={(event) => event.stopPropagation()}>
        <header>
          <strong>Tools</strong>
          <button className="ghost" onClick={onClose}>Close</button>
        </header>
        {!tools.length && <div className="muted small">No tool calls in this conversation yet.</div>}
        {tools.map((tool, index) => (
          <section className="tool-entry" key={`${tool.name}-${index}`}>
            <div className="tool-entry-head">
              <code>{tool.name}</code>
              <button onClick={() => void navigator.clipboard.writeText(tool.arguments)}>Copy command</button>
            </div>
            <pre>{tool.arguments}</pre>
            {tool.preview && <pre className="tool-output">{tool.preview}</pre>}
          </section>
        ))}
      </aside>
    </div>
  );
}
