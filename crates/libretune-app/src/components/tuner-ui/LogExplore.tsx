/**
 * Log Explore — look at a recorded drive without a table in the way.
 *
 * Where the Analyse tab answers "what should this VE cell be", this answers
 * "what actually happened": how long was I above 90 kPa, is AFR lean at high
 * load, and what do the samples look like with the throttle closed ones left
 * out.
 *
 * All of the numbers come from the backend (`analyse_datalog`), which reads
 * every sample of the file. The samples this viewer holds in memory are
 * thinned for long logs, and a distribution taken from thinned data is not
 * the distribution of the drive.
 */

import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { BarChart3, ScatterChart, AlertTriangle } from 'lucide-react';
import './LogExplore.css';

/** One histogram from `analyse_datalog` (see core `datalog::analysis`). */
export interface Histogram {
  channel: string;
  min: number;
  max: number;
  edges: number[];
  counts: number[];
  total: number;
  sampled: boolean;
}

export interface Quantiles {
  channel: string;
  count: number;
  estimated: boolean;
  mean: number;
  p05: number;
  p25: number;
  p50: number;
  p75: number;
  p95: number;
}

/** Points are interleaved `x, y, x, y, …`. */
export interface Scatter {
  xChannel: string;
  yChannel: string;
  points: number[];
  xRange: { min: number; max: number };
  yRange: { min: number; max: number };
  sampleCount: number;
}

export interface LogAnalysis {
  histograms: Histogram[];
  quantiles: Quantiles[];
  scatters: Scatter[];
  totalSamples: number;
  selectedSamples: number;
  channels: string[];
  durationSecs: number;
}

interface LogExploreProps {
  /** Absolute path of the loaded log. The analysis always reads the file. */
  logPath: string;
  /** Channel names as the viewer knows them, to populate pickers immediately. */
  channels: string[];
}

const DEFAULT_BINS = 40;

/** Number formatting that stays readable for both 0.001 and 12,345. */
function fmt(v: number, digits = 2): string {
  if (!Number.isFinite(v)) return '—';
  const abs = Math.abs(v);
  const d = abs >= 1000 ? Math.min(digits, 0) : abs >= 100 ? Math.min(digits, 1) : digits;
  return v.toLocaleString(undefined, { minimumFractionDigits: 0, maximumFractionDigits: d });
}

/** Two picks that are not the same channel, so a scatter is not y = x. */
function validPair(x: string, y: string): boolean {
  return !!x && !!y && x !== y;
}

export default function LogExplore({ logPath, channels }: LogExploreProps) {
  const [histChannel, setHistChannel] = useState('');
  const [xChannel, setXChannel] = useState('');
  const [yChannel, setYChannel] = useState('');
  const [filter, setFilter] = useState('');
  const [bins, setBins] = useState(DEFAULT_BINS);
  const [result, setResult] = useState<LogAnalysis | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  // Incremented per request; a response is applied only if it is still the
  // latest, so a slow earlier run cannot overwrite a newer one's numbers.
  const seq = useRef(0);

  const run = useCallback(async () => {
    const mine = ++seq.current;
    setBusy(true);
    setError(null);
    try {
      const out = await invoke<LogAnalysis>('analyse_datalog', {
        path: logPath,
        request: {
          histograms: histChannel ? [histChannel] : [],
          scatters: validPair(xChannel, yChannel) ? [[xChannel, yChannel]] : [],
          bins,
          filter: filter.trim() || null,
        },
      });
      if (mine !== seq.current) return; // superseded
      setResult(out);
    } catch (e) {
      if (mine !== seq.current) return;
      // The backend's message names the offending channel; show it as is.
      setError(String(e));
      setResult(null);
    } finally {
      if (mine === seq.current) setBusy(false);
    }
  }, [logPath, histChannel, xChannel, yChannel, bins, filter]);

  // Populate pickers once the channel list is known, and whenever the log
  // changes (the viewer may load another file into the same component).
  useEffect(() => {
    if (!channels.length) return;
    setHistChannel((c) => (channels.includes(c) ? c : (channels[0] ?? '')));
    setXChannel((c) => (channels.includes(c) ? c : (channels[0] ?? '')));
    setYChannel((c) => (channels.includes(c) ? c : (channels[1] ?? channels[0] ?? '')));
  }, [channels, logPath]);

  // A new log invalidates the previous result rather than leaving numbers
  // on screen that belong to a different file.
  useEffect(() => {
    seq.current += 1;
    setResult(null);
    setError(null);
  }, [logPath]);

  const hist = result?.histograms[0] ?? null;
  const quant = result?.quantiles[0] ?? null;
  const scatter = result?.scatters[0] ?? null;
  const allFilteredOut = !!result && result.selectedSamples === 0 && result.totalSamples > 0;

  return (
    <div className="log-explore">
      <div className="le-toolbar">
        <label className="le-field">
          <span>Histogram</span>
          <select value={histChannel} onChange={(e) => setHistChannel(e.target.value)} aria-label="Histogram channel">
            {channels.map((c) => <option key={c} value={c}>{c}</option>)}
          </select>
        </label>
        <label className="le-field">
          <span>X</span>
          <select value={xChannel} onChange={(e) => setXChannel(e.target.value)} aria-label="Scatter X channel">
            {channels.map((c) => <option key={c} value={c}>{c}</option>)}
          </select>
        </label>
        <label className="le-field">
          <span>Y</span>
          <select value={yChannel} onChange={(e) => setYChannel(e.target.value)} aria-label="Scatter Y channel">
            {channels.map((c) => <option key={c} value={c}>{c}</option>)}
          </select>
        </label>
        <label className="le-field le-bins">
          <span>Bins</span>
          <input
            type="number"
            min={1}
            max={200}
            value={bins}
            aria-label="Histogram bins"
            onChange={(e) => setBins(Math.max(1, Math.min(200, Number(e.target.value) || DEFAULT_BINS)))}
          />
        </label>
        {/* Named for what it does here. "Analyse" is already the viewer's
            VE-replay button, which is visible above this view.

            Deliberately NOT disabled while busy: analysing a large log can
            take seconds, and the user may change the filter or channels in
            the meantime. A click starts a fresh request, and the `seq` guard
            in `run` ensures only the newest result is ever shown. */}
        <button className="dv-btn dv-primary le-run" onClick={run}>
          {busy ? 'Working… — update again' : 'Update charts'}
        </button>
      </div>

      <label className="le-filter">
        <span>Only samples where</span>
        <input
          type="text"
          value={filter}
          aria-label="Sample filter"
          spellCheck={false}
          autoComplete="off"
          placeholder="e.g. rpm > 2000 && tps > 30"
          onChange={(e) => setFilter(e.target.value)}
          onKeyDown={(e) => { if (e.key === 'Enter') void run(); }}
        />
      </label>

      {error && (
        <div className="dv-error" role="alert">
          <AlertTriangle size={14} /> {error}
        </div>
      )}

      {allFilteredOut && (
        <div className="dv-error" role="alert">
          <AlertTriangle size={14} /> The filter matched none of the {fmt(result!.totalSamples, 0)} samples.
        </div>
      )}

      {result && !error && (
        <div className="dv-meta le-meta" role="status">
          {result.selectedSamples === result.totalSamples
            ? <>All {fmt(result.totalSamples, 0)} samples</>
            : <><strong>{fmt(result.selectedSamples, 0)}</strong> of {fmt(result.totalSamples, 0)} samples</>}
          {' · '}
          {result.durationSecs < 90
            ? `${fmt(result.durationSecs, 1)} s`
            : `${fmt(result.durationSecs / 60, 1)} min`}
        </div>
      )}

      <div className="le-grid">
        <section className="le-panel" aria-label="Distribution">
          <h4><BarChart3 size={14} /> Distribution — {histChannel}</h4>
          {!result ? (
            <p className="dv-note dv-pad">Choose a channel, then Update charts.</p>
          ) : !hist ? (
            <p className="dv-note dv-pad">This channel has no numeric samples in the log.</p>
          ) : (
            <>
              <HistogramChart hist={hist} />
              {quant && (
                <table className="le-stats">
                  <tbody>
                    <tr><th>min</th><td>{fmt(hist.min)}</td><th>max</th><td>{fmt(hist.max)}</td></tr>
                    <tr><th>mean</th><td>{fmt(quant.mean)}</td><th>median</th><td>{fmt(quant.p50)}</td></tr>
                    <tr><th>p05</th><td>{fmt(quant.p05)}</td><th>p95</th><td>{fmt(quant.p95)}</td></tr>
                    <tr><th>p25</th><td>{fmt(quant.p25)}</td><th>p75</th><td>{fmt(quant.p75)}</td></tr>
                  </tbody>
                </table>
              )}
              {hist.sampled && (
                <p className="dv-note">
                  Long log: the shape is from an even sample of it, so these figures are
                  estimates. The sample count and range are exact.
                </p>
              )}
            </>
          )}
        </section>

        <section className="le-panel" aria-label="Scatter">
          <h4>
            <ScatterChart size={14} /> Scatter — {xChannel} vs {yChannel}
          </h4>
          {!result ? (
            <p className="dv-note dv-pad">Pick two different channels, then Update charts.</p>
          ) : !validPair(xChannel, yChannel) ? (
            <p className="dv-note dv-pad">Choose a different channel for X and Y.</p>
          ) : !scatter ? (
            <p className="dv-note dv-pad">No sample has a numeric value for both channels.</p>
          ) : (
            <>
              <ScatterPlot plot={scatter} />
              <p className="dv-note">
                {fmt(scatter.sampleCount, 0)} points
                {scatter.points.length / 2 < scatter.sampleCount && `, ${fmt(scatter.points.length / 2, 0)} shown`}
              </p>
            </>
          )}
        </section>
      </div>
    </div>
  );
}

/** A histogram as SVG bars, drawn from the edges so unequal bins still work. */
function HistogramChart({ hist }: { hist: Histogram }) {
  const W = 420;
  const H = 170;
  const padL = 8;
  const padR = 8;
  const padT = 10;
  const padB = 22;
  const plotW = W - padL - padR;
  const plotH = H - padT - padB;
  const span = hist.max - hist.min;
  const peak = Math.max(...hist.counts, 1);
  const bars = hist.counts.map((count, i) => {
    const x0 = padL + ((hist.edges[i] - hist.min) / span) * plotW;
    const x1 = padL + ((hist.edges[i + 1] - hist.min) / span) * plotW;
    const h = (count / peak) * plotH;
    return <rect key={i} x={x0} y={padT + plotH - h} width={Math.max(0.5, x1 - x0 - 0.5)} height={h} className="le-bar" />;
  });
  const ticks = [0, 0.25, 0.5, 0.75, 1].map((f) => hist.min + span * f);
  return (
    <svg className="le-chart" viewBox={`0 0 ${W} ${H}`} role="img"
      aria-label={`Distribution of ${hist.channel}: ${hist.total} samples from ${fmt(hist.min)} to ${fmt(hist.max)}`}>
      {bars}
      {ticks.map((t) => {
        const x = padL + ((t - hist.min) / span) * plotW;
        return (
          <text key={t} x={x} y={H - 6} textAnchor="middle" className="le-tick">
            {fmt(t, span < 10 ? 1 : 0)}
          </text>
        );
      })}
    </svg>
  );
}

function ScatterPlot({ plot }: { plot: Scatter }) {
  const W = 420;
  const H = 170;
  const padL = 8;
  const padR = 8;
  const padT = 10;
  const padB = 22;
  const plotW = W - padL - padR;
  const plotH = H - padT - padB;
  const xs = plot.xRange.max - plot.xRange.min || 1;
  const ys = plot.yRange.max - plot.yRange.min || 1;
  // Up to ~4000 dots: enough to see the shape without an unusable SVG.
  const total = plot.points.length / 2;
  const step = Math.max(1, Math.ceil(total / 4000));
  const dots: ReactNode[] = [];
  for (let i = 0; i < total; i += step) {
    const x = plot.points[i * 2];
    const y = plot.points[i * 2 + 1];
    const cx = padL + ((x - plot.xRange.min) / xs) * plotW;
    const cy = padT + plotH - ((y - plot.yRange.min) / ys) * plotH;
    dots.push(<circle key={i} cx={cx} cy={cy} r={1.6} className="le-dot" />);
  }
  return (
    <svg className="le-chart" viewBox={`0 0 ${W} ${H}`} role="img"
      aria-label={`${plot.yChannel} against ${plot.xChannel}, ${plot.sampleCount} samples`}>
      {dots}
      <text x={W / 2} y={H - 6} textAnchor="middle" className="le-tick">
        {fmt(plot.xRange.min)} – {fmt(plot.xRange.max)}
      </text>
      <text x={padL + 4} y={padT + 10} className="le-tick">
        {fmt(plot.yRange.max)}
      </text>
      <text x={padL + 4} y={padT + plotH} className="le-tick">
        {fmt(plot.yRange.min)}
      </text>
    </svg>
  );
}
