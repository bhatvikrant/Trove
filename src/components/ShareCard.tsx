import { useCallback, useEffect, useRef, useState } from "react";
import { save } from "@tauri-apps/plugin-dialog";
import { savePng } from "../api";
import { drawShareCard } from "../shareCard";
import { showToast } from "../toast";
import type { TravelOverview } from "../types";
import { useModalFocus } from "../useModalFocus";
import { Icon } from "./Icons";

/** A poster of the year to post anywhere: drawn here, saved as a PNG. */
export function ShareCard({
  data,
  year,
  onClose,
}: {
  data: TravelOverview;
  year: number | null;
  onClose: () => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const [ready, setReady] = useState(false);
  const [saving, setSaving] = useState(false);
  // Don't close under a save in flight.
  const savingRef = useRef(false);
  savingRef.current = saving;
  const close = useCallback(() => {
    if (!savingRef.current) onClose();
  }, [onClose]);
  useModalFocus(ref, close, "[role=dialog]");

  useEffect(() => {
    let alive = true;
    setReady(false);
    drawShareCard(canvasRef.current!, { data, year })
      .then(() => {
        if (!alive) return;
        setReady(true);
        // Save starts disabled, so focus lands on it once the card is drawn.
        requestAnimationFrame(() => {
          if (!ref.current?.contains(document.activeElement) || document.activeElement === ref.current) {
            ref.current?.querySelector<HTMLButtonElement>(".share-save")?.focus();
          }
        });
      })
      .catch((e) => {
        console.error("share card", e);
        if (alive) showToast("Couldn’t draw the share card", { kind: "error" });
      });
    return () => {
      alive = false;
    };
  }, [data, year]);

  const onSave = async () => {
    const canvas = canvasRef.current;
    if (!canvas || !ready) return;
    const path = await save({
      title: "Save Share Card",
      defaultPath: `Trove ${year ?? "Travels"}.png`,
      filters: [{ name: "PNG Image", extensions: ["png"] }],
    });
    if (typeof path !== "string") return;
    setSaving(true);
    try {
      await savePng(path, canvas.toDataURL("image/png").split(",")[1]);
      showToast(`Saved ${path.split("/").pop()}`, { kind: "success" });
      onClose();
    } catch (e) {
      showToast(`Couldn’t save: ${String(e)}`, { kind: "error" });
    } finally {
      setSaving(false);
    }
  };

  return (
    <div className="modal-overlay" onClick={close}>
      <div
        className="modal share-card"
        ref={ref}
        role="dialog"
        aria-modal="true"
        aria-labelledby="share-title"
        tabIndex={-1}
        onClick={(e) => e.stopPropagation()}
      >
        <div className="modal-head">
          <h2 id="share-title">Share Card</h2>
          <button className="btn icon" onClick={close} aria-label="Close" disabled={saving}>
            <Icon name="close" size={14} />
          </button>
        </div>
        <div className="share-card-body">
          <div className={`share-card-frame${ready ? " ready" : ""}`}>
            <canvas
              ref={canvasRef}
              role="img"
              aria-label={`A poster of ${year ?? "all your travels"}: a night map of the places you photographed, with your distance, trips and countries.`}
            />
          </div>
          <div className="share-card-side">
            <p>
              A poster of {year ?? "your travels"}, sized for stories. It shows the towns you went to and your
              totals.
            </p>
            <p className="share-card-note">
              No photos, no coordinates, and nothing near home, so it doesn’t show where you live. Made on this
              Mac; nothing is uploaded.
            </p>
            <button className="btn primary share-save" onClick={onSave} disabled={!ready || saving}>
              {saving ? "Saving…" : "Save PNG…"}
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
