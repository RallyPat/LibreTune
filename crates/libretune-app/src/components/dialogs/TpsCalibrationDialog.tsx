/**
 * TPS Calibration dialog.
 *
 * Captures the closed-throttle and full-throttle ADC endpoints from the live
 * raw TPS channel (Speeduino: `tpsADC`) and writes them to the `tpsMin` /
 * `tpsMax` constants through the normal constant-write path. All names are
 * resolved from the loaded INI by the backend (`get_tps_calibration_info`);
 * INIs that declare none of them have nowhere to write, and the dialog says
 * so instead of offering manual entry to a guessed target.
 *
 * Safe to run with ignition on and engine off — it only reads live data and
 * writes two tune constants, unlike the AFR/thermistor calibrations which
 * must block for EEPROM burns.
 */

import { useCallback, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Dialog, Button, FormField } from "../common";
import { useChannelValue } from "../../stores/realtimeStore";
import "./TpsCalibrationDialog.css";

interface TpsCalibrationDialogProps {
  isOpen: boolean;
  onClose: () => void;
  connected: boolean;
  showToast: (msg: string, kind?: "info" | "success" | "error" | "warning") => void;
}

interface TpsCalibrationInfo {
  adcChannel: string | null;
  minConstant: string | null;
  maxConstant: string | null;
  currentMin: number | null;
  currentMax: number | null;
  minAllowed: number;
  maxAllowed: number;
  units: string | null;
}

export default function TpsCalibrationDialog({
  isOpen,
  onClose,
  connected,
  showToast,
}: TpsCalibrationDialogProps) {
  const [info, setInfo] = useState<TpsCalibrationInfo | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [writing, setWriting] = useState(false);
  const [capturedMin, setCapturedMin] = useState<number | null>(null);
  const [capturedMax, setCapturedMax] = useState<number | null>(null);
  const [manualMin, setManualMin] = useState("");
  const [manualMax, setManualMax] = useState("");
  // Widest sweep observed on the live channel since the dialog opened. Kept
  // in state (not a ref) so the readout re-renders as the throttle moves.
  const [sweep, setSweep] = useState<{ lo: number; hi: number } | null>(null);

  // Live raw ADC, straight from the realtime stream (0 when absent).
  const liveAdc = useChannelValue(info?.adcChannel ?? "", 0);

  useEffect(() => {
    if (!isOpen || !info?.adcChannel) return;
    setSweep((prev) =>
      prev && prev.lo <= liveAdc && prev.hi >= liveAdc
        ? prev
        : { lo: Math.min(prev?.lo ?? liveAdc, liveAdc), hi: Math.max(prev?.hi ?? liveAdc, liveAdc) },
    );
  }, [isOpen, info?.adcChannel, liveAdc]);

  useEffect(() => {
    if (!isOpen) {
      setInfo(null);
      setError(null);
      setCapturedMin(null);
      setCapturedMax(null);
      setManualMin("");
      setManualMax("");
      setSweep(null);
      return;
    }
    let cancelled = false;
    invoke<TpsCalibrationInfo>("get_tps_calibration_info")
      .then((i) => {
        if (cancelled) return;
        setInfo(i);
        setManualMin(i.currentMin != null ? String(Math.round(i.currentMin)) : "");
        setManualMax(i.currentMax != null ? String(Math.round(i.currentMax)) : "");
      })
      .catch((e) => { if (!cancelled) setError(String(e)); });
    return () => { cancelled = true; };
  }, [isOpen]);

  const units = info?.units ?? "ADC";
  const liveMode = !!info?.adcChannel && connected;
  const canWrite = !!info?.minConstant && !!info?.maxConstant;

  const parse = (captured: number | null, text: string): number | null => {
    if (captured != null) return captured;
    if (text.trim() === "") return null;
    const n = Number(text);
    return Number.isFinite(n) ? n : NaN;
  };
  const effectiveMin = parse(capturedMin, manualMin);
  const effectiveMax = parse(capturedMax, manualMax);
  const bothSet =
    effectiveMin != null && effectiveMax != null &&
    !Number.isNaN(effectiveMin) && !Number.isNaN(effectiveMax);

  // Mirrors the backend's rules so the button is disabled before a round trip.
  const spanProblem = (() => {
    if (!bothSet || !info) return null;
    if (effectiveMin! >= effectiveMax!) return "Closed must be below full throttle.";
    if (effectiveMax! - effectiveMin! < 20) return "Span under 20 ADC counts — check the sensor.";
    if (effectiveMin! < info.minAllowed || effectiveMax! > info.maxAllowed) return "Outside the INI's allowed range.";
    return null;
  })();

  const captureClosed = useCallback(() => {
    setCapturedMin(liveAdc);
    showToast(`Captured closed-throttle: ${liveAdc.toFixed(0)} ${units}`, "success");
  }, [liveAdc, units, showToast]);

  const captureWot = useCallback(() => {
    setCapturedMax(liveAdc);
    showToast(`Captured full-throttle: ${liveAdc.toFixed(0)} ${units}`, "success");
  }, [liveAdc, units, showToast]);

  async function handleSave() {
    if (!info?.minConstant || !info?.maxConstant || !bothSet) return;
    setWriting(true);
    setError(null);
    try {
      await invoke("write_tps_calibration", {
        minConstant: info.minConstant,
        minValue: effectiveMin,
        maxConstant: info.maxConstant,
        maxValue: effectiveMax,
      });
      showToast("TPS calibration saved — burn to flash when ready", "success");
      onClose();
    } catch (e) {
      setError(String(e));
    } finally {
      setWriting(false);
    }
  }

  if (!isOpen) return null;

  return (
    <Dialog
      open={isOpen}
      onClose={onClose}
      title="Calibrate Throttle Position Sensor"
      size="md"
    >
      <div className="tpscal-body">
        {error && <p className="tpscal-error" role="alert">{error}</p>}
        {!info && !error && <p className="tpscal-note">Reading INI definition…</p>}
        {info && !canWrite && (
          <p className="tpscal-note">
            This INI does not declare TPS min/max constants, so there is
            nowhere to write a calibration.
          </p>
        )}
        {info && canWrite && (
          <>
            <p className="tpscal-note">
              With ignition on and the engine off, slowly sweep the throttle
              from fully closed to fully open, then capture both endpoints.
              Writes {info.minConstant} and {info.maxConstant}.
            </p>
            {liveMode ? (
              <div className="tpscal-live">
                <div className="tpscal-live-value">
                  <span className="tpscal-live-label">Live raw TPS</span>
                  <span className="tpscal-live-number">{liveAdc.toFixed(0)}</span>
                  <span className="tpscal-live-units">{units}</span>
                </div>
                {sweep && (
                  <div className="tpscal-sweep">
                    Sweep seen: {sweep.lo.toFixed(0)} – {sweep.hi.toFixed(0)} {units}
                  </div>
                )}
                <div className="tpscal-capture-row">
                  <Button variant="secondary" onClick={captureClosed}>
                    Capture Closed ({capturedMin != null ? capturedMin.toFixed(0) : "—"})
                  </Button>
                  <Button variant="secondary" onClick={captureWot}>
                    Capture WOT ({capturedMax != null ? capturedMax.toFixed(0) : "—"})
                  </Button>
                </div>
              </div>
            ) : (
              <p className="tpscal-offline">
                {connected
                  ? "This INI declares no raw TPS channel — enter values manually."
                  : "Not connected — enter values manually."}
              </p>
            )}
            <div className="tpscal-manual-row">
              <FormField label={`Closed throttle (${info.minConstant}, ${units})`}>
                {(id) => (
                  <input
                    id={id}
                    type="number"
                    value={capturedMin != null ? capturedMin.toFixed(0) : manualMin}
                    onChange={(e) => { setCapturedMin(null); setManualMin(e.target.value); }}
                    min={info.minAllowed}
                    max={info.maxAllowed}
                    step={1}
                  />
                )}
              </FormField>
              <FormField label={`Full throttle (${info.maxConstant}, ${units})`}>
                {(id) => (
                  <input
                    id={id}
                    type="number"
                    value={capturedMax != null ? capturedMax.toFixed(0) : manualMax}
                    onChange={(e) => { setCapturedMax(null); setManualMax(e.target.value); }}
                    min={info.minAllowed}
                    max={info.maxAllowed}
                    step={1}
                  />
                )}
              </FormField>
            </div>
            {spanProblem && bothSet && <p className="tpscal-warning">{spanProblem}</p>}
          </>
        )}
      </div>
      <Dialog.Footer>
        <Button variant="secondary" onClick={onClose}>Cancel</Button>
        <Button
          variant="primary"
          onClick={handleSave}
          disabled={writing || !canWrite || !!spanProblem}
          title={spanProblem ?? undefined}
        >
          {writing ? "Saving…" : "Save Calibration"}
        </Button>
      </Dialog.Footer>
    </Dialog>
  );
}
