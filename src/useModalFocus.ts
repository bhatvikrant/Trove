import { useEffect, useRef, type RefObject } from "react";

/**
 * Focus for a modal dialog: move focus in when it opens (to `initial`, which
 * may match the dialog itself, or else the first control), keep Tab inside, close on Escape, and hand focus back to
 * whatever had it when the dialog closes.
 */
export function useModalFocus(ref: RefObject<HTMLElement>, onClose: () => void, initial?: string) {
  const closeRef = useRef(onClose);
  closeRef.current = onClose;

  useEffect(() => {
    const prev = document.activeElement as HTMLElement | null;
    const focusable = () =>
      ref.current?.querySelectorAll<HTMLElement>(
        'input, select, textarea, button:not(:disabled), a[href], [tabindex]:not([tabindex="-1"])'
      ) ?? [];
    const root = ref.current;
    const target = initial ? (root?.matches(initial) ? root : root?.querySelector<HTMLElement>(initial)) : focusable()[0];
    target?.focus();

    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        closeRef.current();
        return;
      }
      if (e.key !== "Tab" || !ref.current) return;
      const f = focusable();
      if (!f.length) return;
      const first = f[0];
      const last = f[f.length - 1];
      if (e.shiftKey && document.activeElement === first) {
        e.preventDefault();
        last.focus();
      } else if (!e.shiftKey && document.activeElement === last) {
        e.preventDefault();
        first.focus();
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => {
      window.removeEventListener("keydown", onKey, true);
      prev?.focus?.();
    };
    // Runs once per opening.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
}
