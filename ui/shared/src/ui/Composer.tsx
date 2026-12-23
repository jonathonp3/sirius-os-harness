import type { ReactNode, RefObject } from "react";

export type ComposerAttachment = { name: string };
export type ComposerImage = { name: string; data: string };

export function Composer({
  prompt,
  onPromptChange,
  onSubmit,
  busy,
  onStop,
  placeholder,
  spellEnabled,
  onToggleSpell,
  attachments,
  images,
  onRemoveAttachment,
  onRemoveImage,
  textareaRef,
  tools,
  extraActions,
}: {
  prompt: string;
  onPromptChange: (value: string) => void;
  onSubmit: () => void;
  busy: boolean;
  onStop: () => void;
  placeholder: string;
  spellEnabled: boolean;
  onToggleSpell: () => void;
  attachments: ComposerAttachment[];
  images: ComposerImage[];
  onRemoveAttachment: (index: number) => void;
  onRemoveImage: (index: number) => void;
  textareaRef?: RefObject<HTMLTextAreaElement | null>;
  tools?: ReactNode;
  extraActions?: ReactNode;
}) {
  return (
    <footer className="composer">
      {(attachments.length > 0 || images.length > 0) && (
        <div className="attachments">
          {attachments.map((file, index) => (
            <span className="attachment" key={`${file.name}-${index}`}>
              {file.name}
              <button onClick={() => onRemoveAttachment(index)}>×</button>
            </span>
          ))}
          {images.map((file, index) => (
            <span className="attachment image-attachment" key={`${file.name}-${index}`}>
              <img src={file.data} alt="" />
              {file.name}
              <button onClick={() => onRemoveImage(index)}>×</button>
            </span>
          ))}
        </div>
      )}
      <textarea
        ref={textareaRef}
        value={prompt}
        onChange={(event) => onPromptChange(event.target.value)}
        onKeyDown={(event) => {
          if (event.key === "Enter" && !event.shiftKey) {
            event.preventDefault();
            onSubmit();
          }
        }}
        placeholder={placeholder}
        rows={3}
        spellCheck={spellEnabled}
        lang="en-AU"
      />
      <div className="composer-actions">
        <span className="composer-tools">
          {tools}
          <span className="composer-hint"><kbd>Enter</kbd> send <span>·</span> <kbd>Shift</kbd>+<kbd>Enter</kbd> newline</span>
        </span>
        <button
          className={`spell-toggle ${spellEnabled ? "active" : ""}`}
          onClick={onToggleSpell}
          title="Toggle spellcheck"
        >
          {spellEnabled ? "Spell ✓" : "Spell"}
        </button>
        {extraActions}
        <button onClick={onStop} disabled={!busy}>Stop</button>
        <button className="primary" onClick={onSubmit} disabled={busy}>Send</button>
      </div>
    </footer>
  );
}
