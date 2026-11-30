/**
 * CurveEditor - Unified curve editing component
 * 
 * Renders and allows editing of 2D curves from INI CurveEditor definitions.
 * Supports both embedded mode (in dialogs) and standalone mode (as a tab).
 */

import React, { useState, useEffect, useRef, useCallback, useMemo } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { ArrowLeft, Save, Flame, Undo2, Redo2, AlertTriangle } from 'lucide-react';
import { GaugeLiveReadout } from '../gauges/GaugeLiveReadout';
import { TsGaugeConfig } from '../dashboards/dashTypes';
import { valueToHeatmapColor, textColorForBackground } from '../../utils/heatmapColors';
import { askNumber } from '../../utils/askNumber';
import { useChannelValue } from '../../stores/realtimeStore';
import { useDialogValueSource } from '../dialogs/DialogValueSource';
import './CurveEditor.css';

/** Simple gauge info from backend INI [GaugeConfigurations] */
export interface SimpleGaugeInfo {
  name: string;
  channel: string;
  title: string;
  units: string;
  lo: number;
  hi: number;
  low_warning: number;
  high_warning: number;
  low_danger: number;
  high_danger: number;
  digits: number;
}

/** Convert SimpleGaugeInfo to TsGaugeConfig for embedded dialog/curve gauges */
export function toTsGaugeConfig(gauge: SimpleGaugeInfo): TsGaugeConfig {
  return {
    id: gauge.name,
    gauge_painter: 'AnalogGauge',
    gauge_style: '',
    output_channel: gauge.channel,
    title: gauge.title,
    units: gauge.units,
    value: 0,
    min: gauge.lo,
    max: gauge.hi,
    min_vp: null,
    max_vp: null,
    default_min: null,
    default_max: null,
    peg_limits: false,
    low_warning: gauge.low_warning,
    high_warning: gauge.high_warning,
    low_critical: gauge.low_danger,
    high_critical: gauge.high_danger,
    low_warning_vp: null,
    high_warning_vp: null,
    low_critical_vp: null,
    high_critical_vp: null,
    back_color: { alpha: 255, red: 40, green: 40, blue: 40 },
    font_color: { alpha: 255, red: 255, green: 255, blue: 255 },
    trim_color: { alpha: 255, red: 192, green: 192, blue: 192 },
    warn_color: { alpha: 255, red: 255, green: 200, blue: 0 },
    critical_color: { alpha: 255, red: 255, green: 0, blue: 0 },
    needle_color: { alpha: 255, red: 255, green: 0, blue: 0 },
    value_digits: gauge.digits,
    label_digits: 0,
    font_family: 'sans-serif',
    font_size_adjustment: 0,
    italic_font: false,
    start_angle: 225,
    sweep_angle: 270,
    face_angle: 0,
    sweep_begin_degree: 0,
    counter_clockwise: false,
    major_ticks: 10,
    minor_ticks: 5,
    relative_x: 0,
    relative_y: 0,
    relative_width: 1,
    relative_height: 1,
    border_width: 0,
    shortest_size: 100,
    shape_locked_to_aspect: true,
    antialiasing_on: true,
    background_image_file_name: null,
    needle_image_file_name: null,
    peak_hold: false,
    history_value: 0,
    history_delay: 0,
    needle_smoothing: 0,
    short_click_action: null,
    long_click_action: null,
    display_value_at_180: false,
  };
}

/** Extended curve data from backend */
export interface CurveData {
  name: string;
  title: string;
  x_bins: number[];
  y_bins: number[];
  x_label: string;
  y_label: string;
  x_axis?: [number, number, number] | null; // [min, max, step]
  y_axis?: [number, number, number] | null;
  x_output_channel?: string | null;
  gauge?: string | null;
  /** Display precision for X bins, from the constant's `digits` column. Absent on stale payloads. */
  x_digits?: number | null;
  /** Display precision for Y bins, from the constant's `digits` column. Absent on stale payloads. */
  y_digits?: number | null;
}

/** Values edited in a curve table (X = coolant/temperature bins, Y = PWM/output). */
export interface CurveBinValues {
  xBins: number[];
  yBins: number[];
}

interface CurveEditorProps {
  /** Curve data from backend */
  data: CurveData;
  /** Whether this is embedded in a dialog (compact mode) */
  embedded?: boolean;
  /** Full TsGaugeConfig for embedded display (optional) */
  gaugeConfig?: TsGaugeConfig | null;
  /** Simple gauge info from INI (alternative to gaugeConfig) */
  simpleGaugeInfo?: SimpleGaugeInfo | null;
  /** Callback when X or Y bin values are modified */
  onValuesChange?: (values: CurveBinValues) => void;
  /** Callback when user wants to go back (standalone mode) */
  onBack?: () => void;
  /** Menu label for display in title */
  menuLabel?: string;
}

export default function CurveEditor({
  data: rawData,
  embedded = false,
  gaugeConfig,
  simpleGaugeInfo,
  onValuesChange,
  onBack,
  menuLabel,
}: CurveEditorProps) {
  const readOnly = !!useDialogValueSource()?.readOnly;
  // Normalize data in case curve data is provided in table-shaped format (xAxis/zValues)
  let data = rawData as CurveData & {
    xAxis?: number[];
    yAxis?: number[];
    zValues?: number[][];
    xLabel?: string;
    yLabel?: string;
  };
  if (data && (!Array.isArray(data.x_bins) || data.x_bins.length === 0) && Array.isArray(data.xAxis)) {
    const normalizedYBins = Array.isArray(data.y_bins)
      ? data.y_bins
      : (Array.isArray(data.zValues) ? (data.zValues[0] ?? []) : []);
    data = {
      ...data,
      x_bins: data.xAxis,
      y_bins: normalizedYBins,
      x_label: data.x_label || data.xLabel || '',
      y_label: data.y_label || data.yLabel || '',
    };
  }
  // Determine if data is valid - used for conditional rendering after hooks
  const hasValidData = 
    data &&
    data.x_bins && Array.isArray(data.x_bins) && data.x_bins.length > 0 &&
    data.y_bins && Array.isArray(data.y_bins) && data.y_bins.length > 0;

  // Use safe fallback values for hooks when data is invalid
  const safeYBins = hasValidData ? data.y_bins : [0];
  const safeXBinsArray = hasValidData ? data.x_bins : [0];
  const safeXOutputChannel = hasValidData && data.x_output_channel ? data.x_output_channel : '';

  // Display precision from the INI `digits` column (issue #331). Falls back
  // to the historical 2 decimals for payloads from an older backend.
  const xDigits = data.x_digits ?? 2;
  const yDigits = data.y_digits ?? 2;

  // Get realtime value for the X output channel from Zustand store
  const xOutputChannelValue = useChannelValue(safeXOutputChannel, undefined);
  
  // Local copies for editing
  const [localXBins, setLocalXBins] = useState<number[]>([...safeXBinsArray]);
  const [localYBins, setLocalYBins] = useState<number[]>([...safeYBins]);
  // Multi-selection: indices of selected points; the anchor is where a
  // shift-click range starts. Single-selection uses below derive from this.
  const [selection, setSelection] = useState<number[]>([]);
  const selectionAnchorRef = useRef<number | null>(null);
  // Dragging state
  const [isDragging, setIsDragging] = useState(false);
  const [dragPointIndex, setDragPointIndex] = useState<number | null>(null);
  // Table input value for editing
  const [editingCell, setEditingCell] = useState<{ index: number; axis: 'x' | 'y' } | null>(null);
  const [editValue, setEditValue] = useState<string>('');
  // Undo/Redo history
  const [history, setHistory] = useState<CurveBinValues[]>([]);
  const [historyIndex, setHistoryIndex] = useState(-1);
  // Context menu state
  const [contextMenu, setContextMenu] = useState<{ x: number; y: number } | null>(null);
  // Axis override state (for manual scaling)
  const [yAxisOverride, setYAxisOverride] = useState<{ min?: number; max?: number; auto: boolean }>({ auto: true });
  const [xAxisOverride, setXAxisOverride] = useState<{ min?: number; max?: number; auto: boolean }>({ auto: true });
  // SVG container ref
  const svgRef = useRef<SVGSVGElement>(null);
  const containerRef = useRef<HTMLDivElement>(null);
  const chartContainerRef = useRef<HTMLDivElement>(null);
  // Embedded mode's chart box is CSS-sized (width: 100%, capped 320-500px —
  // see CurveEditor.css), not fixed — this tracks the box's actual rendered
  // width so the SVG/axes can match it instead of assuming 500px.
  const [measuredChartWidth, setMeasuredChartWidth] = useState<number | null>(null);

  useEffect(() => {
    if (!embedded) return;
    const el = chartContainerRef.current;
    if (!el) return;
    const ro = new ResizeObserver((entries) => {
      const width = entries[0]?.contentRect.width;
      if (width) setMeasuredChartWidth(width);
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, [embedded]);

  // Update local values when data changes
  useEffect(() => {
    if (hasValidData) {
      setLocalXBins([...data.x_bins]);
      setLocalYBins([...data.y_bins]);
    }
  }, [hasValidData, data?.x_bins, data?.y_bins]);

  // Click-outside handler for context menu
  useEffect(() => {
    if (!contextMenu) return;
    
    const handleClickOutside = () => closeContextMenu();
    const handleEscape = (e: KeyboardEvent) => {
      if (e.key === 'Escape') closeContextMenu();
    };
    
    document.addEventListener('click', handleClickOutside);
    document.addEventListener('keydown', handleEscape);
    
    return () => {
      document.removeEventListener('click', handleClickOutside);
      document.removeEventListener('keydown', handleEscape);
    };
  }, [contextMenu]);

  // Helper to compute cell background color based on value position in range
  // Uses centralized heatmap color utility for consistent styling
  const getCellColor = useCallback((value: number, min: number, max: number): string => {
    return valueToHeatmapColor(value, min, max, 'tunerstudio');
  }, []);

  const getHeatmapCellStyle = useCallback((value: number, min: number, max: number): React.CSSProperties => {
    const backgroundColor = getCellColor(value, min, max);
    return {
      backgroundColor,
      color: textColorForBackground(backgroundColor),
    };
  }, [getCellColor]);

  // Chart dimensions based on mode. Embedded width comes from the actual
  // rendered chart box (see the ResizeObserver above) — CSS decides the
  // available space (100%, capped 320-500px), this just matches it; 500 is
  // only a placeholder for the first render before the box is measured.
  const chartWidth = embedded ? Math.round(measuredChartWidth ?? 500) : 500;
  const chartHeight = embedded ? 280 : 350;
  const padding = { top: 30, right: 20, bottom: 40, left: 50 };

  const getNiceStep = useCallback((min: number, max: number, targetTicks: number = 5) => {
    const range = Math.abs(max - min);
    if (!isFinite(range) || range === 0) return 1;
    const rough = range / Math.max(1, targetTicks);
    const pow10 = Math.pow(10, Math.floor(Math.log10(rough)));
    const frac = rough / pow10;
    let niceFrac = 1;
    if (frac >= 5) {
      niceFrac = 5;
    } else if (frac >= 2) {
      niceFrac = 2;
    }
    return niceFrac * pow10;
  }, []);

  // Calculate axis bounds (respecting overrides)
  const xAxis = useMemo(() => {
    // Guard against invalid data - use safe defaults
    if (!hasValidData || !data.x_bins || data.x_bins.length === 0) {
      return { min: 0, max: 100, step: 10 };
    }
    
    const base = data.x_axis 
      ? { min: data.x_axis[0], max: data.x_axis[1], step: data.x_axis[2] }
      : (() => {
          const min = Math.min(...data.x_bins);
          const max = Math.max(...data.x_bins);
          return { min, max, step: getNiceStep(min, max) };
        })();
    
    if (!xAxisOverride.auto) {
      return {
        min: xAxisOverride.min ?? base.min,
        max: xAxisOverride.max ?? base.max,
        step: base.step
      };
    }
    return base;
  }, [hasValidData, data?.x_axis, data?.x_bins, xAxisOverride]);

  const yAxis = useMemo(() => {
    // Guard against invalid data - use safe defaults
    if (!hasValidData || !localYBins || localYBins.length === 0) {
      return { min: 0, max: 100, step: 10 };
    }
    
    const yMin = Math.min(...localYBins);
    const yMax = Math.max(...localYBins);
    const dataPadding = (yMax - yMin) * 0.1 || 0.5;
    
    const base = data.y_axis 
      ? { min: data.y_axis[0], max: data.y_axis[1], step: data.y_axis[2] }
      : (() => {
          const min = yMin - dataPadding;
          const max = yMax + dataPadding;
          return { min, max, step: getNiceStep(min, max) };
        })();
    
    if (!yAxisOverride.auto) {
      return {
        min: yAxisOverride.min ?? base.min,
        max: yAxisOverride.max ?? base.max,
        step: base.step
      };
    }
    return base;
  }, [hasValidData, data?.y_axis, localYBins, yAxisOverride]);

  // Scale functions
  const scaleX = useCallback((x: number) => {
    const range = xAxis.max - xAxis.min || 1;
    return padding.left + ((x - xAxis.min) / range) * (chartWidth - padding.left - padding.right);
  }, [xAxis, chartWidth, padding]);

  const scaleY = useCallback((y: number) => {
    const range = yAxis.max - yAxis.min || 1;
    return chartHeight - padding.bottom - ((y - yAxis.min) / range) * (chartHeight - padding.top - padding.bottom);
  }, [yAxis, chartHeight, padding]);

  const unscaleY = useCallback((screenY: number) => {
    const range = yAxis.max - yAxis.min || 1;
    const normalized = (chartHeight - padding.bottom - screenY) / (chartHeight - padding.top - padding.bottom);
    return yAxis.min + normalized * range;
  }, [yAxis, chartHeight, padding]);

  // Generate grid lines with limited labels for readability
  const gridLines = useMemo(() => {
    const lines: { x1: number; y1: number; x2: number; y2: number; label?: string; isAxis?: boolean }[] = [];
    
    // X-axis: INI step value is the number of divisions, not the step size
    // Limit to ~7 labels max for readability
    const xRange = xAxis.max - xAxis.min;
    const xDivisions = Math.min(xAxis.step || 10, 10); // step is actually division count
    const xStep = xRange / xDivisions;
    
    // Calculate a nice round step value
    const xNiceStep = Math.ceil(xStep / 10) * 10 || xStep; // Round to nearest 10
    const xLabelStep = xRange / Math.min(7, Math.ceil(xRange / xNiceStep));
    
    for (let x = xAxis.min; x <= xAxis.max + 0.001; x += xLabelStep) {
      const roundedX = Math.round(x);
      lines.push({
        x1: scaleX(roundedX), y1: padding.top,
        x2: scaleX(roundedX), y2: chartHeight - padding.bottom,
        label: roundedX.toFixed(xDigits),
        isAxis: roundedX === xAxis.min
      });
    }
    
    // Y-axis: Similar treatment - step is division count
    const yRange = yAxis.max - yAxis.min;
    const yDivisions = Math.min(yAxis.step || 10, 10);
    const yLabelStep = yRange / yDivisions;
    
    for (let y = yAxis.min; y <= yAxis.max + 0.001; y += yLabelStep) {
      lines.push({
        x1: padding.left, y1: scaleY(y),
        x2: chartWidth - padding.right, y2: scaleY(y),
        label: y.toFixed(yDigits),
        isAxis: Math.abs(y - yAxis.min) < 0.001
      });
    }
    
    return lines;
  }, [xAxis, yAxis, scaleX, scaleY, chartWidth, chartHeight, padding, xDigits, yDigits]);

  // Polyline points
  const polylinePoints = useMemo(() => {
    if (!hasValidData || localXBins.length === 0) return '';
    return localXBins.map((x, i) => `${scaleX(x)},${scaleY(localYBins[i] ?? 0)}`).join(' ');
  }, [hasValidData, localXBins, localYBins, scaleX, scaleY]);

  // Live cursor position
  const liveCursor = useMemo(() => {
    if (!hasValidData || localXBins.length === 0) return null;
    if (xOutputChannelValue === undefined || !data.x_output_channel) return null;
    const xValue = xOutputChannelValue;
    
    // Find the interpolated Y value (supports ascending or descending bins)
    let yValue = localYBins[0] ?? 0;
    const ascending = localXBins[0] <= localXBins[localXBins.length - 1];
    for (let i = 0; i < localXBins.length - 1; i++) {
      const start = localXBins[i];
      const end = localXBins[i + 1];
      const inRange = ascending
        ? xValue >= start && xValue <= end
        : xValue <= start && xValue >= end;
      if (inRange) {
        const denom = end - start;
        const t = denom !== 0 ? (xValue - start) / denom : 0;
        yValue = (localYBins[i] ?? 0) + t * ((localYBins[i + 1] ?? 0) - (localYBins[i] ?? 0));
        break;
      }
    }
    if ((ascending && xValue > localXBins[localXBins.length - 1]) || (!ascending && xValue < localXBins[localXBins.length - 1])) {
      yValue = localYBins[localYBins.length - 1] ?? 0;
    }
    
    return { x: xValue, y: yValue, screenX: scaleX(xValue), screenY: scaleY(yValue) };
  }, [hasValidData, xOutputChannelValue, data?.x_output_channel, localXBins, localYBins, scaleX, scaleY]);

  // Persist changes to backend
  const persistCurveValues = useCallback(async (xBins: number[], yBins: number[]) => {
    if (readOnly) return;
    try {
      await invoke('update_curve_data', {
        curveName: data.name,
        xValues: xBins,
        yValues: yBins,
      });
      onValuesChange?.({ xBins, yBins });
    } catch (err) {
      console.error('Failed to update curve:', err);
    }
  }, [data.name, onValuesChange, readOnly]);

  const currentSnapshot = useCallback(
    (): CurveBinValues => ({ xBins: [...localXBins], yBins: [...localYBins] }),
    [localXBins, localYBins],
  );

  // Push current state to history before making changes
  const pushHistory = useCallback(() => {
    const snapshot = currentSnapshot();
    const newHistory = history.slice(0, historyIndex + 1);
    newHistory.push(snapshot);
    setHistory(newHistory);
    setHistoryIndex(newHistory.length - 1);
  }, [currentSnapshot, history, historyIndex]);

  // Undo last change
  const undo = useCallback(() => {
    if (historyIndex >= 0) {
      const previousState = history[historyIndex];
      setLocalXBins(previousState.xBins);
      setLocalYBins(previousState.yBins);
      setHistoryIndex(historyIndex - 1);
      persistCurveValues(previousState.xBins, previousState.yBins);
    }
  }, [history, historyIndex, persistCurveValues]);

  // Redo last undone change
  const redo = useCallback(() => {
    if (historyIndex < history.length - 1) {
      const nextState = history[historyIndex + 1];
      setHistoryIndex(historyIndex + 1);
      setLocalXBins(nextState.xBins);
      setLocalYBins(nextState.yBins);
      persistCurveValues(nextState.xBins, nextState.yBins);
    }
  }, [history, historyIndex, persistCurveValues]);

  // Keyboard shortcuts for undo/redo
  useEffect(() => {
    const handleKeyDown = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key === 'z' && !e.shiftKey) {
        e.preventDefault();
        undo();
      } else if ((e.ctrlKey || e.metaKey) && (e.key === 'y' || (e.key === 'z' && e.shiftKey))) {
        e.preventDefault();
        redo();
      }
    };
    
    const container = containerRef.current;
    if (container) {
      container.addEventListener('keydown', handleKeyDown);
      return () => container.removeEventListener('keydown', handleKeyDown);
    }
  }, [undo, redo]);

  // ----- Multi-selection helpers -----
  // Curves are small (typically ≤ 32 points) and ordered by row, so a set of
  // row indices is enough and keeps the operations simple.
  const selectedPoint = selection.length === 1 ? selection[0] : null;
  const hasSelection = selection.length > 0;

  const clearSelection = useCallback(() => {
    selectionAnchorRef.current = null;
    setSelection([]);
  }, []);

  const selectOnly = useCallback((index: number) => {
    selectionAnchorRef.current = index;
    setSelection([index]);
  }, []);

  const toggleSelection = useCallback((index: number) => {
    selectionAnchorRef.current = index;
    setSelection((prev) =>
      prev.includes(index) ? prev.filter((i) => i !== index) : [...prev, index].sort((a, b) => a - b),
    );
  }, []);

  // Extend from the anchor to `index`. The anchor lives in a ref so this
  // callback has no dependency on the current selection.
  const selectRangeTo = useCallback((index: number) => {
    const anchor = selectionAnchorRef.current ?? index;
    selectionAnchorRef.current = anchor;
    const lo = Math.min(anchor, index);
    const hi = Math.max(anchor, index);
    setSelection(Array.from({ length: hi - lo + 1 }, (_, i) => lo + i));
  }, []);

  // Row click semantics matching the 2D table editors: plain click selects,
  // ctrl/⌘-click toggles, shift-click extends from the anchor.
  const handleRowClick = (e: React.MouseEvent, index: number) => {
    if (e.shiftKey) {
      selectRangeTo(index);
    } else if (e.ctrlKey || e.metaKey) {
      toggleSelection(index);
    } else {
      selectOnly(index);
    }
  };

  const selectAllPoints = useCallback(() => {
    setSelection(localYBins.map((_, i) => i));
  }, [localYBins]);

  // Apply an operation to every selected Y value, with history and persist.
  // `op` receives (currentValue, index) and returns the new value.
  const applyToSelection = useCallback(
    (op: (value: number, index: number) => number, opName: string) => {
      if (selection.length === 0 || readOnly) return;
      pushHistory();
      const next = [...localYBins];
      for (const i of selection) {
        next[i] = Math.max(yAxis.min, Math.min(yAxis.max, op(next[i] ?? 0, i)));
      }
      setLocalYBins(next);
      persistCurveValues(localXBins, next);
      console.debug(`[CurveEditor] ${opName} applied to ${selection.length} points`);
    },
    [selection, readOnly, pushHistory, localYBins, yAxis, persistCurveValues, localXBins],
  );

  // ----- Batch operations on the selection (table-editor parity) -----
  const setSelectionEqual = useCallback(() => {
    if (selection.length === 0) return;
    const value = askNumber(`Set ${selection.length} points to value:`, localYBins[selection[0]] ?? 0);
    if (value === null) return;
    applyToSelection(() => value, 'set-equal');
  }, [selection, localYBins, applyToSelection]);

  const nudgeSelection = useCallback(
    (delta: number) => {
      if (selection.length === 0) return;
      // A usable step for any unit: ~1% of the axis span, falling back to 1
      // for a degenerate axis. Clamping in applyToSelection covers the edges.
      const span = yAxis.max - yAxis.min;
      const step = Number.isFinite(span) && span > 0 ? span / 100 : 1;
      applyToSelection((v) => v + delta * step, delta > 0 ? 'increase' : 'decrease');
    },
    [selection, yAxis, applyToSelection],
  );

  const scaleSelection = useCallback(() => {
    if (selection.length === 0) return;
    const factor = askNumber('Scale selected points by factor:', 1.0);
    if (factor === null || !Number.isFinite(factor)) return;
    applyToSelection((v) => v * factor, 'scale');
  }, [selection, applyToSelection]);

  const interpolateSelection = useCallback(() => {
    // Linear between the two selection endpoints; needs ≥2 selected points.
    if (selection.length < 2 || readOnly) return;
    const first = selection[0];
    const last = selection[selection.length - 1];
    const y1 = localYBins[first] ?? 0;
    const y2 = localYBins[last] ?? 0;
    applyToSelection((_, i) => {
      const t = last === first ? 0 : (i - first) / (last - first);
      return y1 + t * (y2 - y1);
    }, 'interpolate');
  }, [selection, localYBins, applyToSelection, readOnly]);

  const smoothSelection = useCallback(() => {
    // 1-2-1 weighted moving average over the selected span, endpoints held.
    if (selection.length < 3 || readOnly) return;
    const first = selection[0];
    const last = selection[selection.length - 1];
    applyToSelection((_, i) => {
      if (i === first || i === last) return localYBins[i] ?? 0;
      const prev = localYBins[i - 1] ?? 0;
      const cur = localYBins[i] ?? 0;
      const next = localYBins[i + 1] ?? 0;
      return (prev + 2 * cur + next) / 4;
    }, 'smooth');
  }, [selection, localYBins, applyToSelection, readOnly]);

  // Keyboard: selection + batch ops (same keys the table editors use).
  useEffect(() => {
    const container = containerRef.current;
    if (!container) return;
    const handleKeyDown = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement;
      // Don't hijack typing in cell inputs.
      if (target.tagName === 'INPUT' || target.tagName === 'TEXTAREA' || target.isContentEditable) return;

      if ((e.ctrlKey || e.metaKey) && (e.key === 'a' || e.key === 'A')) {
        e.preventDefault();
        selectAllPoints();
        return;
      }
      // Ctrl/Cmd combos other than Ctrl+A belong to other handlers (undo/redo, save).
      if (e.ctrlKey || e.metaKey) return;
      if (e.key === 'Escape') {
        clearSelection();
        return;
      }
      if (!hasSelection) return;
      if (e.key === '=') { e.preventDefault(); setSelectionEqual(); }
      else if (e.key === '>') { e.preventDefault(); nudgeSelection(1); }
      else if (e.key === '<') { e.preventDefault(); nudgeSelection(-1); }
      else if (e.key === '*') { e.preventDefault(); scaleSelection(); }
      else if (e.key === '/') { e.preventDefault(); interpolateSelection(); }
      else if (e.key === 's' || e.key === 'S') { e.preventDefault(); smoothSelection(); }
    };
    container.addEventListener('keydown', handleKeyDown);
    return () => container.removeEventListener('keydown', handleKeyDown);
  }, [hasSelection, selectAllPoints, clearSelection, setSelectionEqual, nudgeSelection, scaleSelection, interpolateSelection, smoothSelection]);

  // Handle mouse down on a point - push history first
  const handlePointMouseDown = (e: React.MouseEvent, index: number) => {
    e.preventDefault();
    e.stopPropagation();
    pushHistory(); // Save state before editing
    setIsDragging(true);
    setDragPointIndex(index);
    // A drag moves this one point, so a plain click selects only it; the
    // modifiers still build a multi-selection for the batch operations.
    if (e.shiftKey) selectRangeTo(index);
    else if (e.ctrlKey || e.metaKey) toggleSelection(index);
    else selectOnly(index);
  };

  /** Move the currently dragged point to the given clientY (shared by point-grab, chart-grab, and window listeners). */
  const updateDragFromClientY = useCallback((clientY: number, pointIndex: number | null = dragPointIndex) => {
    if (pointIndex === null || !svgRef.current) return;
    const rect = svgRef.current.getBoundingClientRect();
    const screenY = clientY - rect.top;
    let newY = unscaleY(screenY);
    // Clamp to axis bounds
    newY = Math.max(yAxis.min, Math.min(yAxis.max, newY));
    setLocalYBins(prev => {
      const next = [...prev];
      next[pointIndex] = newY;
      return next;
    });
  }, [dragPointIndex, unscaleY, yAxis]);

  // Click anywhere in the plot area to grab the nearest point and drag it
  // (TS-style curve editing — no need to hit the small point circles).
  const handleChartMouseDown = (e: React.MouseEvent) => {
    if (e.button !== 0 || !svgRef.current || !hasValidData || localXBins.length === 0) return;
    const rect = svgRef.current.getBoundingClientRect();
    const sx = e.clientX - rect.left;
    const sy = e.clientY - rect.top;
    // Only react to clicks inside the plot area
    if (
      sx < padding.left || sx > chartWidth - padding.right ||
      sy < padding.top || sy > chartHeight - padding.bottom
    ) {
      return;
    }
    // Find the nearest bin by screen X distance
    let nearest = 0;
    let bestDist = Infinity;
    localXBins.forEach((x, i) => {
      const d = Math.abs(scaleX(x) - sx);
      if (d < bestDist) {
        bestDist = d;
        nearest = i;
      }
    });
    e.preventDefault();
    pushHistory();
    setIsDragging(true);
    setDragPointIndex(nearest);
    selectOnly(nearest);
    // Immediately snap the grabbed point to the clicked Y
    updateDragFromClientY(e.clientY, nearest);
  };

  // Handle mouse up to end dragging
  const handleMouseUp = useCallback(() => {
    if (isDragging && dragPointIndex !== null) {
      persistCurveValues(localXBins, localYBins);
    }
    setIsDragging(false);
    setDragPointIndex(null);
  }, [isDragging, dragPointIndex, localXBins, localYBins, persistCurveValues]);

  // While dragging, track the mouse at window level so the drag continues
  // smoothly outside the SVG and always commits on release.
  useEffect(() => {
    if (!isDragging) return;
    const onMove = (e: MouseEvent) => updateDragFromClientY(e.clientY);
    const onUp = () => handleMouseUp();
    window.addEventListener('mousemove', onMove);
    window.addEventListener('mouseup', onUp);
    return () => {
      window.removeEventListener('mousemove', onMove);
      window.removeEventListener('mouseup', onUp);
    };
  }, [isDragging, updateDragFromClientY, handleMouseUp]);

  const commitCellEdit = useCallback(
    (index: number, axis: 'x' | 'y') => {
      const parsed = parseFloat(editValue);
      if (isNaN(parsed)) {
        setEditingCell(null);
        return;
      }

      if (axis === 'x') {
        const clamped = Math.max(xAxis.min, Math.min(xAxis.max, parsed));
        const newXBins = [...localXBins];
        newXBins[index] = clamped;
        setLocalXBins(newXBins);
        persistCurveValues(newXBins, localYBins);
      } else {
        const clamped = Math.max(yAxis.min, Math.min(yAxis.max, parsed));
        const newYBins = [...localYBins];
        newYBins[index] = clamped;
        setLocalYBins(newYBins);
        persistCurveValues(localXBins, newYBins);
      }
      setEditingCell(null);
    },
    [editValue, xAxis, yAxis, localXBins, localYBins, persistCurveValues],
  );

  // Handle table cell edit
  const handleCellDoubleClick = (index: number, axis: 'x' | 'y') => {
    pushHistory();
    setEditingCell({ index, axis });
    setEditValue(
      (axis === 'x' ? localXBins[index] : localYBins[index]).toFixed(axis === 'x' ? xDigits : yDigits),
    );
  };

  const handleCellKeyDown = (e: React.KeyboardEvent, index: number, axis: 'x' | 'y') => {
    if (e.key === 'Enter') {
      commitCellEdit(index, axis);
    } else if (e.key === 'Escape') {
      setEditingCell(null);
    }
  };

  const handleCellBlur = (index: number, axis: 'x' | 'y') => {
    commitCellEdit(index, axis);
  };

  // Row click handling lives with the selection helpers (handleRowClick).

  // Context menu handlers
  const handleContextMenu = (e: React.MouseEvent) => {
    e.preventDefault();
    setContextMenu({ x: e.clientX, y: e.clientY });
  };

  const closeContextMenu = () => {
    setContextMenu(null);
  };

  const setYAxisMin = () => {
    const value = askNumber('Set Y Axis Minimum:', yAxis.min);
    if (value !== null) {
      setYAxisOverride(prev => ({ ...prev, min: value, auto: false }));
    }
    closeContextMenu();
  };

  const setYAxisMax = () => {
    const value = askNumber('Set Y Axis Maximum:', yAxis.max);
    if (value !== null) {
      setYAxisOverride(prev => ({ ...prev, max: value, auto: false }));
    }
    closeContextMenu();
  };

  const setXAxisMin = () => {
    const value = askNumber('Set X Axis Minimum:', xAxis.min);
    if (value !== null) {
      setXAxisOverride(prev => ({ ...prev, min: value, auto: false }));
    }
    closeContextMenu();
  };

  const setXAxisMax = () => {
    const value = askNumber('Set X Axis Maximum:', xAxis.max);
    if (value !== null) {
      setXAxisOverride(prev => ({ ...prev, max: value, auto: false }));
    }
    closeContextMenu();
  };

  const toggleYAxisAuto = () => {
    setYAxisOverride(prev => ({ ...prev, auto: !prev.auto }));
    closeContextMenu();
  };

  const toggleXAxisAuto = () => {
    setXAxisOverride(prev => ({ ...prev, auto: !prev.auto }));
    closeContextMenu();
  };

  // Render error state if data is invalid (after all hooks have been called)
  if (!hasValidData) {
    const getErrorMessage = () => {
      if (!data) {
        return {
          summary: 'No curve data available.',
          details: 'The curve data object is null or undefined. This may indicate a backend loading error.',
          suggestion: 'Check the browser console for curve loading errors from get_curve_data.',
        };
      }
      if (!data.x_bins || !Array.isArray(data.x_bins) || data.x_bins.length === 0) {
        const xAxisConstant = data.name.replace(/Curve$/, 'Bins').replace(/Table$/, 'Bins');
        return {
          summary: `No X-axis bins available for curve "${data.title || data.name}".`,
          details: `Curve "${data.name}" has x_bins: ${JSON.stringify(data.x_bins)}`,
          suggestion: `The X-axis constant (possibly "${xAxisConstant}") may not be loaded from the tune file. Check if a string constant before it is disrupting offset calculation.`,
        };
      }
      if (!data.y_bins || !Array.isArray(data.y_bins) || data.y_bins.length === 0) {
        return {
          summary: `No Y-axis bins available for curve "${data.title || data.name}".`,
          details: `Curve "${data.name}" has y_bins: ${JSON.stringify(data.y_bins)}`,
          suggestion: 'The Y-axis constant may not be loaded from the tune file or may have zero elements.',
        };
      }
      return {
        summary: 'Unknown curve data error.',
        details: `Curve name: "${data.name}", x_bins: ${data.x_bins?.length ?? 0}, y_bins: ${data.y_bins?.length ?? 0}`,
        suggestion: 'Check browser console for more details.',
      };
    };

    const errorInfo = getErrorMessage();

    return (
      <div className="curve-editor curve-error-state" style={{ padding: '20px', textAlign: 'center' }}>
        <h3 style={{ color: 'var(--error)', marginBottom: '8px', display: 'inline-flex', alignItems: 'center', gap: 8 }}>
          <AlertTriangle size={20} aria-hidden /> Curve Data Error
        </h3>
        <p style={{ color: 'var(--text-muted)', marginBottom: '12px' }}>{errorInfo.summary}</p>
        <details style={{ textAlign: 'left', background: 'rgba(0,0,0,0.2)', padding: '12px', borderRadius: '6px', marginBottom: '12px' }}>
          <summary style={{ cursor: 'pointer', color: 'var(--text-muted)' }}>Diagnostic Details</summary>
          <pre style={{ fontSize: '11px', marginTop: '8px', whiteSpace: 'pre-wrap', color: 'var(--text-secondary)' }}>
{errorInfo.details}

Suggestion: {errorInfo.suggestion}
          </pre>
        </details>
        {onBack && (
          <button onClick={onBack} style={{ marginTop: '8px', display: 'inline-flex', alignItems: 'center', gap: 6 }} className="btn btn-secondary">
            <ArrowLeft size={14} /> Go Back
          </button>
        )}
      </div>
    );
  }

  // Display title
  const displayTitle = menuLabel 
    ? `${menuLabel} (${data.name})` 
    : data.title || data.name;

  // Gauge value from store
  const gaugeValue = xOutputChannelValue ?? 0;

  console.log(`[CurveEditor] Rendering curve '${data.name}' in ${embedded ? 'embedded' : 'standalone'} mode with ${localXBins.length} points`);

  const renderCurveTableBody = () =>
    localXBins.map((x, i) => {
      const xValue = x ?? 0;
      const yValue = localYBins[i] ?? 0;
      const xCellStyle = getHeatmapCellStyle(xValue, xAxis.min, xAxis.max);
      const yCellStyle = getHeatmapCellStyle(yValue, yAxis.min, yAxis.max);
      const editingX = editingCell?.index === i && editingCell.axis === 'x';
      const editingY = editingCell?.index === i && editingCell.axis === 'y';

      return (
        <tr
          key={i}
          className={selection.includes(i) ? 'selected' : ''}
          onClick={(e) => handleRowClick(e, i)}
        >
          <td
            className="x-cell"
            style={xCellStyle}
            onDoubleClick={() => handleCellDoubleClick(i, 'x')}
          >
            {editingX ? (
              <input
                type="text"
                value={editValue}
                onChange={(e) => setEditValue(e.target.value)}
                onKeyDown={(e) => handleCellKeyDown(e, i, 'x')}
                onBlur={() => handleCellBlur(i, 'x')}
                autoFocus
              />
            ) : (
              xValue.toFixed(xDigits)
            )}
          </td>
          <td
            className="y-cell"
            style={yCellStyle}
            onDoubleClick={() => handleCellDoubleClick(i, 'y')}
          >
            {editingY ? (
              <input
                type="text"
                value={editValue}
                onChange={(e) => setEditValue(e.target.value)}
                onKeyDown={(e) => handleCellKeyDown(e, i, 'y')}
                onBlur={() => handleCellBlur(i, 'y')}
                autoFocus
              />
            ) : (
              yValue.toFixed(yDigits)
            )}
          </td>
        </tr>
      );
    });

  return (
    <div
      className={`curve-editor ${embedded ? 'embedded' : 'standalone'}`}
      ref={containerRef}
      tabIndex={0} // Enable keyboard focus for undo/redo shortcuts
    >
      {/* Header - only for standalone mode */}
      {!embedded && (
        <div className="curve-editor-header">
          <button className="back-button" onClick={onBack} title="Back">
            <ArrowLeft size={18} />
          </button>
          <h2 className="curve-title">{displayTitle}</h2>
          <div className="curve-toolbar">
            <button 
              className="toolbar-btn" 
              title="Undo (Ctrl+Z)" 
              onClick={undo}
              disabled={historyIndex < 0}
            >
              <Undo2 size={16} />
            </button>
            <button 
              className="toolbar-btn" 
              title="Redo (Ctrl+Y)" 
              onClick={redo}
              disabled={historyIndex >= history.length - 1}
            >
              <Redo2 size={16} />
            </button>
            <div className="toolbar-separator" />
            <button className="toolbar-btn" title="Save">
              <Save size={16} />
            </button>
            <button className="toolbar-btn" title="Burn to ECU">
              <Flame size={16} />
            </button>
          </div>
        </div>
      )}

      {/* Title for embedded mode */}
      {embedded && (
        <div className="curve-embedded-title">{displayTitle}</div>
      )}

      <div className="curve-content">
        {/* Chart area */}
        <div className="curve-chart-container" ref={chartContainerRef} onContextMenu={handleContextMenu}>
          <svg
            ref={svgRef}
            width={chartWidth}
            height={chartHeight}
            className="curve-svg"
            style={{ cursor: isDragging ? 'ns-resize' : 'crosshair' }}
            onMouseDown={handleChartMouseDown}
          >
            {/* Background */}
            <rect
              x={padding.left}
              y={padding.top}
              width={chartWidth - padding.left - padding.right}
              height={chartHeight - padding.top - padding.bottom}
              fill="#1a1a1a"
            />

            {/* Grid lines */}
            {gridLines.map((line, i) => (
              <line
                key={i}
                x1={line.x1}
                y1={line.y1}
                x2={line.x2}
                y2={line.y2}
                stroke={line.isAxis ? '#666' : '#333'}
                strokeWidth={line.isAxis ? 2 : 1}
              />
            ))}

            {/* X axis labels */}
            {gridLines
              .filter(l => l.x1 === l.x2 && l.label) // Vertical lines = X axis
              .map((line, i) => (
                <text
                  key={`x-${i}`}
                  x={line.x1}
                  y={chartHeight - padding.bottom + 15}
                  textAnchor="middle"
                  fill="#888"
                  fontSize="10"
                >
                  {line.label}
                </text>
              ))}

            {/* Y axis labels */}
            {gridLines
              .filter(l => l.y1 === l.y2 && l.label) // Horizontal lines = Y axis
              .map((line, i) => (
                <text
                  key={`y-${i}`}
                  x={padding.left - 5}
                  y={line.y1 + 3}
                  textAnchor="end"
                  fill="#888"
                  fontSize="10"
                >
                  {line.label}
                </text>
              ))}

            {/* Axis titles */}
            <text
              x={chartWidth / 2}
              y={chartHeight - 5}
              textAnchor="middle"
              fill="#aaa"
              fontSize="12"
            >
              {data.x_label}
            </text>
            <text
              x={12}
              y={chartHeight / 2}
              textAnchor="middle"
              fill="#aaa"
              fontSize="12"
              transform={`rotate(-90, 12, ${chartHeight / 2})`}
            >
              {data.y_label}
            </text>

            {/* Data line */}
            <polyline
              points={polylinePoints}
              fill="none"
              stroke="#f5d742"
              strokeWidth="2"
            />

            {/* Data points */}
            {localXBins.map((x, i) => (
              <circle
                key={i}
                cx={scaleX(x ?? 0)}
                cy={scaleY(localYBins[i] ?? 0)}
                r={selectedPoint === i ? 8 : 6}
                fill={selection.includes(i) ? '#7ec8ff' : '#f5d742'}
                stroke={selectedPoint === i ? '#fff' : '#000'}
                strokeWidth="2"
                style={{ cursor: 'ns-resize' }}
                onMouseDown={(e) => handlePointMouseDown(e, i)}
              />
            ))}

            {/* Live cursor */}
            {liveCursor && (
              <>
                {/* Vertical line */}
                <line
                  x1={liveCursor.screenX}
                  y1={padding.top}
                  x2={liveCursor.screenX}
                  y2={chartHeight - padding.bottom}
                  stroke="#ff4444"
                  strokeWidth="1"
                  strokeDasharray="4,2"
                />
                {/* Highlight point */}
                <circle
                  cx={liveCursor.screenX}
                  cy={liveCursor.screenY}
                  r="5"
                  fill="#ff4444"
                  stroke="#fff"
                  strokeWidth="2"
                />
              </>
            )}
          </svg>
        </div>

        {/* Bottom section: gauge + data table (embedded only uses stacked layout) */}
        {embedded ? (
          <div className="curve-bottom-section">
            <div className="curve-data-table">
          <table>
            <thead>
              <tr>
                <th>{data.x_label}</th>
                <th>{data.y_label}</th>
              </tr>
            </thead>
            <tbody>{renderCurveTableBody()}</tbody>
          </table>
        </div>
            {(gaugeConfig || simpleGaugeInfo) && (
              <GaugeLiveReadout
                className="curve-live-readout"
                gaugeInfo={simpleGaugeInfo}
                gaugeConfig={gaugeConfig}
                value={gaugeValue}
              />
            )}
          </div>
        ) : (
          /* Standalone mode: table beside chart */
          <div className="curve-data-table">
            <table>
              <thead>
                <tr>
                  <th>{data.x_label}</th>
                  <th>{data.y_label}</th>
                </tr>
              </thead>
              <tbody>{renderCurveTableBody()}</tbody>
            </table>
          </div>
        )}
      </div>

      {/* Context menu: selection operations + axis scaling */}
      {contextMenu && (
        <div
          className="curve-context-menu"
          style={{ left: contextMenu.x, top: contextMenu.y }}
          onClick={(e) => e.stopPropagation()}
        >
          {hasSelection && (
            <>
              <div className="context-menu-section">
                <div className="context-menu-header">Selected Points ({selection.length})</div>
                <div className="context-menu-item" onClick={() => { setSelectionEqual(); closeContextMenu(); }}>Set Equal… (=)</div>
                <div className="context-menu-item" onClick={() => { nudgeSelection(1); closeContextMenu(); }}>Increase (&gt;)</div>
                <div className="context-menu-item" onClick={() => { nudgeSelection(-1); closeContextMenu(); }}>Decrease (&lt;)</div>
                <div className="context-menu-item" onClick={() => { scaleSelection(); closeContextMenu(); }}>Scale… (*)</div>
                <div className="context-menu-item" onClick={() => { interpolateSelection(); closeContextMenu(); }}>Interpolate (/)</div>
                <div className="context-menu-item" onClick={() => { smoothSelection(); closeContextMenu(); }}>Smooth (s)</div>
                <div className="context-menu-item" onClick={() => { clearSelection(); closeContextMenu(); }}>Clear Selection (Esc)</div>
              </div>
              <div className="context-menu-divider" />
            </>
          )}
          <div className="context-menu-section">
            <div className="context-menu-header">Y Axis</div>
            <div className="context-menu-item" onClick={setYAxisMin}>Set Minimum...</div>
            <div className="context-menu-item" onClick={setYAxisMax}>Set Maximum...</div>
            <div className="context-menu-item" onClick={toggleYAxisAuto}>
              <input type="checkbox" checked={yAxisOverride.auto} readOnly /> Auto Scale
            </div>
          </div>
          <div className="context-menu-divider" />
          <div className="context-menu-section">
            <div className="context-menu-header">X Axis</div>
            <div className="context-menu-item" onClick={setXAxisMin}>Set Minimum...</div>
            <div className="context-menu-item" onClick={setXAxisMax}>Set Maximum...</div>
            <div className="context-menu-item" onClick={toggleXAxisAuto}>
              <input type="checkbox" checked={xAxisOverride.auto} readOnly /> Auto Scale
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
