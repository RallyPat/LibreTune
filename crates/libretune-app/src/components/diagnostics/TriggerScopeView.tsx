/**
 * Trigger Oscilloscope view.
 *
 * Renders `csv`-kind diagnostic loggers as multi-trace plots: rusEFI/FOME's
 * `triggerScope` (raw ADC voltage of the crank and cam inputs) and the
 * MegaSquirt MAP/MAF "engine loggers", which pack their samples into bit
 * fields.
 *
 * `csv` is not one shape of logger, so nothing here assumes volts or a
 * channel count. Which fields become traces is decided per logger from the
 * INI's own `recordField` list:
 *
 *   - a field whose unit is "Flag" is a single status bit, not a signal, and
 *     is never plotted;
 *   - fields that share the same bit range are the same bits read two ways
 *     (MS2: `sampleRpm` and `toothno` both start at bit 0, selected by
 *     `rpmPrint`). Plotting both would overlay two unrelated quantities, so
 *     only the first-declared of a group is drawn;
 *   - everything else is one trace, autoscaled on its own.
 *
 * The capture path is the same `start_tooth_capture` backend command the
 * tooth/composite views use; the backend is kind-agnostic and decodes against
 * whatever recordFields the INI declares.
 */

import React, { useState, useEffect, useRef, useCallback, useMemo } from "react";
import { Square, Play, Download, X } from "lucide-react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useToast } from "../../contexts/ToastContext";
import "./TriggerScopeView.css";

/** A record as the backend emits it: INI field names to scaled values. */
export interface ScopeRecord {
  index: number;
  fields: Record<string, number>;
}

/** One INI `recordField`: name, unit, and where it sits in the record. */
export interface LoggerField {
  name: string;
  label: string;
  startBit: number;
  bitCount: number;
  units: string;
}

export interface DiagnosticLogger {
  name: string;
  label: string;
  kind: string;
  /** Only present on `csv`-kind loggers as far as this view is concerned. */
  fields?: LoggerField[];
  dataReadCommand?: string;
}

interface CaptureStatus {
  logger: string;
  records: number;
  reads: number;
  emptyReads: number;
  running: boolean;
  note: string | null;
}

/** A long capture exceeds anything a scope view can usefully draw. */
const MAX_POINTS = 40000;

/** More traces than this is unreadable; the INI's order decides which show. */
const MAX_TRACES = 4;

/**
 * Decide which of a logger's fields to plot, and under what label.
 *
 * Exported for tests: this is where the "csv is several shapes" rule lives.
 */
export function pickTraces(fields: LoggerField[]): LoggerField[] {
  const out: LoggerField[] = [];
  // Bit ranges already claimed by a plotted field, as [start, end) bit index.
  const claimed: Array<[number, number]> = [];
  const overlaps = (f: LoggerField) =>
    claimed.some(([s, e]) => f.startBit < e && s < f.startBit + f.bitCount);

  for (const f of fields) {
    // A status bit is not a signal. Dropped BEFORE it can claim bits, so
    // flags that sit on top of a value field never block that field.
    if (f.units.trim().toLowerCase() === "flag") continue;
    // Overlaps a field already chosen: the same bits read another way (MS2:
    // `sampleRpm` is bits 0-13, `toothno` is bits 0-12, selected by
    // `rpmPrint`). The INI declares the primary reading first, so keep that.
    if (overlaps(f)) continue;
    claimed.push([f.startBit, f.startBit + f.bitCount]);
    out.push(f);
    if (out.length >= MAX_TRACES) break;
  }
  return out;
}

/** Label for a trace, with its unit when the INI gives one. */
export function traceLabel(f: LoggerField): string {
  const u = f.units.trim();
  return u ? `${f.label} (${u})` : f.label;
}

interface TriggerScopeViewProps {
  onClose?: () => void;
}

export const TriggerScopeView: React.FC<TriggerScopeViewProps> = ({ onClose }) => {
  const [loggers, setLoggers] = useState<DiagnosticLogger[]>([]);
  const [selectedLogger, setSelectedLogger] = useState<string | null>(null);
  const [traces, setTraces] = useState<LoggerField[]>([]);
  const [samples, setSamples] = useState<number[][]>([]);
  const [isCapturing, setIsCapturing] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [zoomLevel, setZoomLevel] = useState(1);
  const [scrollOffset, setScrollOffset] = useState(0);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const { showToast } = useToast();

  // Mirrors `samples` synchronously (see the composite view for why).
  const samplesRef = useRef<number[][]>([]);
  // The trace list a capture was started with; records are mapped against it.
  const tracesRef = useRef<LoggerField[]>([]);

  // The selectable loggers: every csv-kind one that has at least one plottable field.
  const usable = useMemo(
    () => loggers.filter((l) => l.kind === "csv" && pickTraces(l.fields ?? []).length > 0),
    [loggers],
  );

  useEffect(() => {
    let cancelled = false;
    invoke<DiagnosticLogger[]>("list_diagnostic_loggers")
      .then((all) => {
        if (cancelled) return;
        setLoggers(all);
        const first = all.find((l) => l.kind === "csv" && pickTraces(l.fields ?? []).length > 0);
        setSelectedLogger(first?.name ?? null);
      })
      .catch((err) => { if (!cancelled) setError(String(err)); });
    return () => { cancelled = true; };
  }, []);

  // The trace set follows the selected logger.
  useEffect(() => {
    const logger = loggers.find((l) => l.name === selectedLogger);
    setTraces(logger ? pickTraces(logger.fields ?? []) : []);
  }, [loggers, selectedLogger]);

  useEffect(() => {
    let unlisten: (() => void) | null = null;
    const setup = async () => {
      unlisten = await listen<ScopeRecord[]>("tooth-log-records", (event) => {
        const active = tracesRef.current;
        if (active.length === 0) return;
        const mapped = event.payload.map((r) => active.map((f) => r.fields[f.name] ?? 0));
        setSamples((prev) => {
          const next = prev.concat(mapped);
          const capped = next.length > MAX_POINTS ? next.slice(-MAX_POINTS) : next;
          samplesRef.current = capped;
          return capped;
        });
      });
    };
    setup();
    return () => { if (unlisten) unlisten(); };
  }, []);

  // Draw the traces.
  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas || samples.length < 2 || traces.length === 0) return;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;

    const { width, height } = canvas;
    const padding = { left: 96, right: 20, top: 16, bottom: 40 };
    const plotWidth = width - padding.left - padding.right;
    const plotHeight = height - padding.top - padding.bottom;
    const laneHeight = plotHeight / traces.length;

    ctx.fillStyle = "#0f0f1a";
    ctx.fillRect(0, 0, width, height);
    ctx.font = "12px monospace";

    const total = samples.length;
    const visible = Math.max(2, Math.floor(total / zoomLevel));
    const start = Math.floor(scrollOffset * Math.max(0, total - visible));
    const view = samples.slice(start, start + visible);
    if (view.length < 2) return;

    const colors = ["#4ec9b0", "#d7ba7d", "#569cd6", "#c586c0"];

    traces.forEach((f, t) => {
      const top = padding.top + laneHeight * t;
      const mid = top + laneHeight / 2;
      const half = laneHeight / 2 - 12;

      // Per-trace autoscale over the visible window.
      let lo = Infinity;
      let hi = -Infinity;
      for (const s of view) {
        const v = s[t] ?? 0;
        if (v < lo) lo = v;
        if (v > hi) hi = v;
      }
      if (!Number.isFinite(lo) || !Number.isFinite(hi) || hi - lo < 1e-9) {
        // A flat (or all-zero) trace: centre it instead of dividing by zero.
        lo -= 1;
        hi += 1;
      }
      const span = hi - lo;
      const fmt = (v: number) => (Math.abs(v) >= 100 ? v.toFixed(0) : v.toFixed(2));

      const color = colors[t % colors.length];

      // Lane label and the value range it is scaled to.
      ctx.fillStyle = color;
      ctx.textAlign = "left";
      ctx.fillText(traceLabel(f), 10, top + 14);
      ctx.fillStyle = "#888";
      ctx.textAlign = "right";
      ctx.fillText(fmt(hi), padding.left - 8, top + 16);
      ctx.fillText(fmt(lo), padding.left - 8, top + laneHeight - 6);

      // Lane separator.
      ctx.strokeStyle = "#2a2a3a";
      ctx.lineWidth = 1;
      ctx.beginPath();
      ctx.moveTo(padding.left, top + laneHeight);
      ctx.lineTo(width - padding.right, top + laneHeight);
      ctx.stroke();

      // The trace.
      ctx.strokeStyle = color;
      ctx.lineWidth = 1.5;
      ctx.beginPath();
      view.forEach((s, i) => {
        const x = padding.left + (plotWidth * i) / (view.length - 1);
        const y = mid - ((s[t] ?? 0) - lo) / span * half * 2;
        if (i === 0) ctx.moveTo(x, y);
        else ctx.lineTo(x, y);
      });
      ctx.stroke();
    });

    // Sample-number axis.
    ctx.fillStyle = "#888";
    ctx.textAlign = "center";
    for (let i = 0; i <= 8; i++) {
      const x = padding.left + (plotWidth * i) / 8;
      const sampleNo = start + Math.floor((view.length - 1) * (i / 8));
      ctx.fillText(`#${sampleNo}`, x, height - padding.bottom + 22);
    }
  }, [samples, traces, zoomLevel, scrollOffset]);

  const handleCapture = useCallback(async () => {
    const logger = loggers.find((l) => l.name === selectedLogger);
    if (!logger) {
      setError("This ECU definition declares no csv-type scope logger.");
      return;
    }
    const active = pickTraces(logger.fields ?? []);
    if (active.length === 0 || !logger.dataReadCommand) {
      setError(`'${logger.label}' declares nothing this view can plot.`);
      return;
    }

    setIsCapturing(true);
    setError(null);
    setSamples([]);
    samplesRef.current = [];
    tracesRef.current = active;

    try {
      // Resolves on natural completion AND after a manual Stop.
      const status = await invoke<CaptureStatus>("start_tooth_capture", {
        loggerName: logger.name,
      });
      if (status.note) setError(status.note);
      if (status.records === 0) {
        setError(status.note ?? "No samples captured. The logger needs the engine cranking or running.");
      }
    } catch (err) {
      setError(String(err));
    } finally {
      setIsCapturing(false);
    }
  }, [loggers, selectedLogger]);

  const handleStop = useCallback(async () => {
    try {
      await invoke("stop_tooth_capture");
    } catch (err) {
      console.error("Failed to stop scope capture:", err);
    }
    setIsCapturing(false);
  }, []);

  const handleExport = useCallback(async () => {
    const rows = samplesRef.current;
    const active = tracesRef.current;
    if (rows.length === 0 || active.length === 0) return;
    const lines = ["Sample," + active.map((f) => traceLabel(f)).join(",")];
    rows.forEach((r, i) => lines.push(`${i},${r.join(",")}`));
    try {
      const { save } = await import("@tauri-apps/plugin-dialog");
      const path = await save({
        defaultPath: "trigger_scope.csv",
        filters: [{ name: "CSV", extensions: ["csv"] }],
      });
      if (!path) return;
      await invoke("write_text_file", { path, contents: lines.join("\n") });
      showToast("Scope capture exported", "success");
    } catch (err) {
      setError(String(err));
    }
  }, [showToast]);

  const nothingDeclared = loggers.length > 0 && usable.length === 0;

  return (
    <div className="trigger-scope-view">
      <div className="trigger-scope-header">
        <h2>Trigger Oscilloscope</h2>
        <div className="trigger-scope-controls">
          {usable.length > 1 && (
            <select
              className="logger-picker"
              aria-label="Scope logger"
              value={selectedLogger ?? ""}
              onChange={(e) => { setSelectedLogger(e.target.value); setSamples([]); samplesRef.current = []; }}
              disabled={isCapturing}
            >
              {usable.map((l) => (
                <option key={l.name} value={l.name}>{l.label}</option>
              ))}
            </select>
          )}
          <button
            className={`capture-btn ${isCapturing ? "capturing" : ""}`}
            onClick={isCapturing ? handleStop : handleCapture}
            disabled={nothingDeclared}
          >
            {isCapturing
              ? <><Square size={14} fill="currentColor" /> Stop</>
              : <><Play size={14} fill="currentColor" /> Capture</>}
          </button>
          <div className="zoom-controls">
            <label>Zoom:</label>
            <input
              type="range"
              min="1"
              max="20"
              step="1"
              value={zoomLevel}
              aria-label="Zoom"
              onChange={(e) => { setZoomLevel(parseFloat(e.target.value)); setScrollOffset(0); }}
            />
            <span>{zoomLevel}x</span>
            {zoomLevel > 1 && (
              <>
                <label>Scroll:</label>
                <input
                  type="range"
                  min="0"
                  max="1"
                  step="0.01"
                  value={scrollOffset}
                  aria-label="Scroll"
                  onChange={(e) => setScrollOffset(parseFloat(e.target.value))}
                />
              </>
            )}
          </div>
          <button className="export-btn" onClick={handleExport} disabled={samples.length === 0}>
            <Download size={14} /> Export
          </button>
          {onClose && (
            <button className="close-btn" onClick={onClose} aria-label="Close">
              <X size={14} />
            </button>
          )}
        </div>
      </div>

      {error && <div className="trigger-scope-error" role="alert">{error}</div>}

      <div className="trigger-scope-stats">
        <div className="stat">
          <span className="stat-label">Traces:</span>
          <span className="stat-value">{traces.map(traceLabel).join(", ") || "—"}</span>
        </div>
        <div className="stat">
          <span className="stat-label">Samples:</span>
          <span className="stat-value">{samples.length.toLocaleString()}</span>
        </div>
      </div>

      <div className="trigger-scope-canvas-container">
        <canvas ref={canvasRef} className="trigger-scope-canvas" width={900} height={420} />
        {samples.length === 0 && !isCapturing && (
          <div className="trigger-scope-empty">
            {nothingDeclared ? (
              <p>This ECU's csv loggers declare no plottable fields.</p>
            ) : (
              <>
                <p>No capture yet. Click Capture, then crank or run the engine.</p>
                <p className="hint">Needs a csv-type logger (rusEFI/FOME call it the Trigger Oscilloscope).</p>
              </>
            )}
          </div>
        )}
      </div>
    </div>
  );
};

export default TriggerScopeView;
