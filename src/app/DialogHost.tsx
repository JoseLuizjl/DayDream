import { useEffect, useRef } from "react";
import { useStore } from "../state/store";

export function DialogHost() {
  const dialog = useStore((s) => s.dialog);
  const element = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    if (dialog) element.current?.showModal();
  }, [dialog]);
  if (!dialog) return null;
  return (
    <dialog
      ref={element}
      aria-labelledby="dialog-title"
      onCancel={(e) => {
        e.preventDefault();
        // Escape only backs out of dialogs that offer to.
        dialog.actions.find((a) => a.label === "Cancel")?.run();
      }}
    >
      <h2 id="dialog-title">{dialog.title}</h2>
      <p>{dialog.text}</p>
      <div className="dialog-actions">
        {dialog.actions.map((a) => (
          <button key={a.label} type="button" className={a.primary ? "primary" : ""} autoFocus={a.primary} onClick={a.run}>
            {a.label}
          </button>
        ))}
      </div>
    </dialog>
  );
}
