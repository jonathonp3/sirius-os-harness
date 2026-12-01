import { useEffect, useState } from "react";
import { client } from "@sirius/harness-ui";
import type { AutomationTask } from "@sirius/harness-ui";

export function TasksPanel({ open, onClose }: { open: boolean; onClose: () => void }) {
  const [tasks, setTasks] = useState<AutomationTask[]>([]);
  const [title, setTitle] = useState("");
  const [prompt, setPrompt] = useState("");
  const [time, setTime] = useState("09:00");
  const [frequency, setFrequency] = useState("daily");
  const [error, setError] = useState("");

  async function refresh() {
    try { setTasks(await client().automations()); setError(""); }
    catch (err) { setError(String(err)); }
  }
  useEffect(() => { if (open) void refresh(); }, [open]);

  async function create() {
    if (!title.trim() || !prompt.trim()) return;
    try {
      await client().createAutomation({ title: title.trim(), prompt: prompt.trim(), frequency, time });
      setTitle(""); setPrompt("");
      await refresh();
    } catch (err) { setError(String(err)); }
  }

  if (!open) return null;
  return (
    <div className="files-scrim" onClick={onClose}>
      <aside className="tools-panel" onClick={(event) => event.stopPropagation()}>
        <header><strong>Tasks</strong><button className="ghost" onClick={onClose}>Close</button></header>
        {error && <div className="error">{error}</div>}
        <section className="tool-entry">
          <input placeholder="Task title" value={title} onChange={(e) => setTitle(e.target.value)} />
          <textarea placeholder="Prompt" value={prompt} onChange={(e) => setPrompt(e.target.value)} rows={3} />
          <div className="action-row">
            <select value={frequency} onChange={(e) => setFrequency(e.target.value)}>
              <option value="daily">Daily</option>
              <option value="weekdays">Weekdays</option>
              <option value="weekly">Weekly</option>
            </select>
            <input type="time" value={time} onChange={(e) => setTime(e.target.value)} />
            <button className="primary" onClick={() => void create()}>Create</button>
          </div>
        </section>
        {tasks.map((task) => (
          <section className="tool-entry" key={task.id}>
            <strong>{task.title}</strong>
            <div className="muted small">{task.frequency} · {task.time} · {task.ended ? "ended" : task.paused ? "paused" : "active"}</div>
            <div className="action-row">
              <button onClick={() => void client().automationAction(task.id, "run").then(refresh)}>Run</button>
              <button onClick={() => void client().automationAction(task.id, task.paused ? "resume" : "pause").then(refresh)}>{task.paused ? "Resume" : "Pause"}</button>
              <button onClick={() => void client().automationAction(task.id, "end").then(refresh)}>End</button>
              <button onClick={() => void client().deleteAutomation(task.id).then(refresh)}>Delete</button>
            </div>
          </section>
        ))}
        {!tasks.length && !error && <div className="muted small">No tasks.</div>}
      </aside>
    </div>
  );
}
