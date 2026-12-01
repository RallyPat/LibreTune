import { useState, useEffect, useRef, useMemo } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Plus, Trash2, Save, Calculator, AlertCircle, CheckCircle, Download, Upload } from 'lucide-react';
import { Dialog, Button, FormField } from '../common';
import './MathChannelsDialog.css';

interface UserMathChannel {
  name: string;
  units: string;
  expression: string;
}

/** Result of `check_math_expression`: syntax plus which names fail to resolve. */
interface MathExpressionCheck {
  syntaxOk: boolean;
  message: string;
  unknownVariables: string[];
}

/** Result of `preview_math_expression`: a live value, or why there is none. */
interface MathExpressionPreview {
  value: number | null;
  inputs: [string, number | null][];
  note: string | null;
}

interface ChannelInfo {
  name: string;
}

interface MathChannelsDialogProps {
  onClose: () => void;
}

/** Debounce for validation + preview; long enough to skip mid-word keystrokes. */
const CHECK_DEBOUNCE_MS = 400;
const NEW_CHANNEL = '__NEW__';

/** Compact fixed-point formatting for preview numbers (no exponent noise). */
function formatValue(v: number): string {
  if (!Number.isFinite(v)) return String(v);
  return String(Number(v.toPrecision(6)));
}

export default function MathChannelsDialog({ onClose }: MathChannelsDialogProps) {
  const [channels, setChannels] = useState<UserMathChannel[]>([]);
  const [editingId, setEditingId] = useState<string | null>(null); // channel name, or NEW_CHANNEL

  // Form state
  const [name, setName] = useState('');
  const [units, setUnits] = useState('');
  const [expression, setExpression] = useState('');

  const [validationMsg, setValidationMsg] = useState<string | null>(null);
  const [unknownVars, setUnknownVars] = useState<string[]>([]);
  const [preview, setPreview] = useState<MathExpressionPreview | null>(null);
  const [channelNames, setChannelNames] = useState<string[]>([]);
  const [isValid, setIsValid] = useState(false);
  const [isDirty, setIsDirty] = useState(false);

  // Autocomplete state for the expression input
  const [acItems, setAcItems] = useState<string[]>([]);
  const [acIndex, setAcIndex] = useState(0);
  const exprInputRef = useRef<HTMLInputElement>(null);
  const fileImportRef = useRef<HTMLInputElement>(null);

  // Increments on every edit. A check response is applied only if its
  // sequence is still current, so a slow earlier request can never overwrite
  // the verdict (or the preview number) for newer text.
  const checkSeq = useRef(0);

  const loadChannels = async () => {
    try {
      const result = await invoke<UserMathChannel[]>('get_math_channels');
      setChannels(result);
    } catch (err) {
      console.error('Failed to load channels:', err);
    }
  };

  useEffect(() => {
    loadChannels();
    invoke<ChannelInfo[]>('get_available_channels')
      .then((list) => setChannelNames(list.map((c) => c.name)))
      .catch(() => setChannelNames([]));
  }, []);

  // Debounced validation + live preview
  useEffect(() => {
    checkSeq.current += 1;
    const seq = checkSeq.current;
    setUnknownVars([]);
    setPreview(null);
    // Deliberately does NOT touch the suggestion list. This effect runs on
    // every keystroke, so clearing the list here would race the list that
    // updateAutocomplete sets in the same event (React applies both in one
    // batch and the later write wins, which is why it happened to work, but
    // relying on that ordering is fragile). onChange / onBlur own the list.

    if (!expression.trim()) {
      setIsValid(false);
      setValidationMsg(null);
      return;
    }
    // Don't validate if we just loaded the form and haven't touched it (unless it's new)
    if (editingId && !isDirty && editingId !== NEW_CHANNEL) {
      const current = channels.find((c) => c.name === editingId);
      if (current && current.expression === expression) {
        setIsValid(true);
        return;
      }
    }

    const timer = setTimeout(async () => {
      try {
        const check = await invoke<MathExpressionCheck>('check_math_expression', { expr: expression });
        if (seq !== checkSeq.current) return; // superseded by newer text
        setIsValid(check.syntaxOk);
        setValidationMsg(check.message);
        setUnknownVars(check.unknownVariables);
        if (!check.syntaxOk) return;
      } catch (err) {
        if (seq !== checkSeq.current) return;
        setIsValid(false);
        setValidationMsg(String(err));
        return;
      }
      // The preview is best-effort: the syntax verdict above stands on its own.
      try {
        const p = await invoke<MathExpressionPreview>('preview_math_expression', { expr: expression });
        if (seq === checkSeq.current) setPreview(p);
      } catch {
        /* leave the preview empty */
      }
    }, CHECK_DEBOUNCE_MS);
    return () => clearTimeout(timer);
    // `channels` is read for the untouched-form shortcut only; re-fetching the
    // list must not re-run the check.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [expression, editingId, isDirty]);

  // Last caret position, so the list can be re-derived without a new keystroke.
  const caretRef = useRef(0);
  // True while the user is composing in the expression field. Set by every
  // keystroke, cleared on blur. This, rather than document.activeElement, is
  // what decides whether a late-arriving channel list may open suggestions:
  // jsdom does not focus an input on fireEvent.change, and a real browser
  // can report focus elsewhere mid-composition (IME), so keying on focus
  // makes the behaviour depend on something neither the user nor the test
  // controls.
  const composingRef = useRef(false);

  // Channel names for autocomplete (INI output channels + math channels).
  const allChannelNames = useMemo(
    () => Array.from(new Set([...channelNames, ...channels.map((c) => c.name)])).sort(),
    [channelNames, channels],
  );

  // Autocomplete: offer channel names matching the identifier being typed.
  // Reads the text before the caret, so it works for edits in the middle of
  // an expression and not only for typing at the end.
  const updateAutocomplete = (text: string, caret: number) => {
    caretRef.current = caret;
    const m = text.slice(0, caret).match(/[A-Za-z_][A-Za-z0-9_]*$/);
    if (!m) {
      setAcItems([]);
      return;
    }
    const prefix = m[0].toLowerCase();
    // An exact, known name is finished; don't pop a list over it.
    const exact = allChannelNames.some((n) => n.toLowerCase() === prefix);
    const matches = exact
      ? []
      : allChannelNames.filter((n) => n.toLowerCase().startsWith(prefix)).slice(0, 8);
    setAcItems(matches);
    setAcIndex(0);
  };

  // The channel list is fetched asynchronously. If the user typed before it
  // arrived, their first keystroke got no suggestions; re-derive the list
  // once the names are known (and drop any that no longer match). Only
  // while the user is composing in the field.
  useEffect(() => {
    if (composingRef.current) {
      updateAutocomplete(expression, caretRef.current);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [allChannelNames]);

  const acceptAutocomplete = (item: string) => {
    const input = exprInputRef.current;
    const caret = input?.selectionStart ?? expression.length;
    const before = expression.slice(0, caret);
    const after = expression.slice(caret);
    const m = before.match(/[A-Za-z_][A-Za-z0-9_]*$/);
    if (!m) return;
    const next = before.slice(0, before.length - m[0].length) + item + after;
    const newPos = before.length - m[0].length + item.length;
    setExpression(next);
    setIsDirty(true);
    setAcItems([]);
    requestAnimationFrame(() => {
      if (!exprInputRef.current) return;
      exprInputRef.current.focus();
      exprInputRef.current.setSelectionRange(newPos, newPos);
    });
  };

  const handleExpressionKeyDown = (e: React.KeyboardEvent<HTMLInputElement>) => {
    if (acItems.length === 0) return;
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      setAcIndex((i) => Math.min(i + 1, acItems.length - 1));
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      setAcIndex((i) => Math.max(i - 1, 0));
    } else if (e.key === 'Tab' || e.key === 'Enter') {
      // Tab/Enter accept the suggestion instead of moving focus or submitting.
      e.preventDefault();
      acceptAutocomplete(acItems[acIndex]);
    } else if (e.key === 'Escape') {
      e.preventDefault();
      setAcItems([]);
    }
  };

  const resetForm = () => {
    setEditingId(null);
    setName('');
    setUnits('');
    setExpression('');
    setValidationMsg(null);
    setUnknownVars([]);
    setPreview(null);
    setIsValid(false);
    setIsDirty(false);
    setAcItems([]);
  };

  const handleSelect = (channel: UserMathChannel) => {
    setEditingId(channel.name);
    setName(channel.name);
    setUnits(channel.units);
    setExpression(channel.expression);
    setValidationMsg(null);
    setUnknownVars([]);
    setPreview(null);
    setIsValid(true); // saved channels were validated when they were saved
    setIsDirty(false);
    setAcItems([]);
  };

  const handleNew = () => {
    resetForm();
    setName('NewChannel');
    setEditingId(NEW_CHANNEL);
    setIsDirty(true);
  };

  const handleDelete = async (targetName: string) => {
    if (!confirm(`Delete channel "${targetName}"?`)) return;

    try {
      await invoke('delete_math_channel', { name: targetName });
      await loadChannels();
      if (editingId === targetName) {
        resetForm();
      }
    } catch (err) {
      alert(`Failed to delete: ${err}`);
    }
  };

  const handleExport = async () => {
    try {
      const { save } = await import('@tauri-apps/plugin-dialog');
      const path = await save({
        defaultPath: 'math_channels.json',
        filters: [{ name: 'Math Channels', extensions: ['json'] }],
      });
      if (!path) return;
      // LibreTune's own command; the app does not bundle the fs plugin.
      await invoke('write_text_file', { path, contents: JSON.stringify(channels, null, 2) });
    } catch (err) {
      alert(`Export failed: ${err}`);
    }
  };

  const handleImportFile = async (file: File) => {
    let imported = 0;
    const failures: string[] = [];
    try {
      const parsed: unknown = JSON.parse(await file.text());
      if (!Array.isArray(parsed)) throw new Error('expected a JSON array of channels');

      for (const [i, raw] of parsed.entries()) {
        const c = (raw ?? {}) as Partial<UserMathChannel>;
        const next: UserMathChannel = {
          name: String(c.name ?? '').trim(),
          units: String(c.units ?? ''),
          expression: String(c.expression ?? '').trim(),
        };
        if (!next.name || !next.expression) {
          failures.push(`entry ${i + 1}: missing name or expression`);
          continue;
        }
        // The backend compiles each channel, so an invalid expression is
        // rejected there; report it per channel instead of losing the import.
        try {
          await invoke('set_math_channel', { channel: next });
          imported += 1;
        } catch (err) {
          failures.push(`"${next.name}": ${err}`);
        }
      }
      await loadChannels();
    } catch (err) {
      failures.push(String(err));
    }
    if (failures.length > 0) {
      alert(`Imported ${imported} channel(s).\n\nCould not import:\n${failures.join('\n')}`);
    }
  };

  const handleSave = async () => {
    if (!name.trim() || !isValid || !expression.trim()) return;

    const channel: UserMathChannel = {
      name: name.trim(),
      units: units.trim(),
      expression: expression.trim(),
    };

    try {
      await invoke('set_math_channel', { channel });
      await loadChannels();
      setEditingId(channel.name); // Switch to edit mode for the saved channel
      setIsDirty(false);
    } catch (err) {
      alert(`Failed to save: ${err}`);
    }
  };

  const titleNode = (
    <>
      <Calculator size={18} /> Math Channels
    </>
  );

  return (
    <Dialog
      open
      onClose={onClose}
      title={titleNode}
      size="xl"
      className="math-channels-dialog"
    >
      <Dialog.Body className="math-channels-body">
        <div className="channels-list">
          <div className="channels-list-header">
            <h3>Defined Channels</h3>
            <button className="btn-add" onClick={handleNew} title="Add New Channel" aria-label="Add new channel">
              <Plus size={18} />
            </button>
          </div>
          <div className="channels-list-items">
            {channels.map((c) => (
              <div
                key={c.name}
                className={`channel-item ${editingId === c.name ? 'active' : ''}`}
                onClick={() => handleSelect(c)}
              >
                <span className="channel-name">{c.name}</span>
                <span className="channel-expr">{c.expression}</span>
              </div>
            ))}
            {channels.length === 0 && (
              <div className="empty-channels">
                No custom channels defined
              </div>
            )}
          </div>
        </div>

        <div className="channel-editor">
          {!editingId ? (
            <div className="editor-placeholder">
              <Calculator size={48} />
              <p>Select a channel to edit or create a new one</p>
              <Button variant="primary" onClick={handleNew}>Create New Channel</Button>
            </div>
          ) : (
            <div className="editor-form">
              <div className="form-row">
                <div style={{ flex: 2 }}>
                  <FormField label="Channel Name">
                    {(id) => (
                      <input
                        id={id}
                        value={name}
                        onChange={(e) => { setName(e.target.value); setIsDirty(true); }}
                        placeholder="e.g. Boost_PSI"
                        disabled={editingId !== NEW_CHANNEL && editingId !== name}
                        spellCheck={false}
                      />
                    )}
                  </FormField>
                </div>
                <div style={{ flex: 1 }}>
                  <FormField label="Units">
                    {(id) => (
                      <input
                        id={id}
                        value={units}
                        onChange={(e) => { setUnits(e.target.value); setIsDirty(true); }}
                        placeholder="psi"
                      />
                    )}
                  </FormField>
                </div>
              </div>

              <FormField label="Expression">
                {(id) => (
                  <div className="expression-input-wrap">
                    <input
                      id={id}
                      ref={exprInputRef}
                      className="font-mono"
                      value={expression}
                      onChange={(e) => {
                        setExpression(e.target.value);
                        setIsDirty(true);
                        composingRef.current = true;
                        updateAutocomplete(e.target.value, e.target.selectionStart ?? e.target.value.length);
                      }}
                      onKeyDown={handleExpressionKeyDown}
                      onFocus={() => { composingRef.current = true; }}
                      onBlur={() => {
                        composingRef.current = false;
                        setAcItems([]);
                      }}
                      placeholder="(map - 100) * 0.145"
                      autoComplete="off"
                      spellCheck={false}
                      role="combobox"
                      aria-autocomplete="list"
                      aria-expanded={acItems.length > 0}
                    />
                    {acItems.length > 0 && (
                      <ul className="expression-autocomplete" role="listbox" aria-label="Channel suggestions">
                        {acItems.map((item, i) => (
                          <li
                            key={item}
                            role="option"
                            aria-selected={i === acIndex}
                            className={i === acIndex ? 'active' : ''}
                            // onMouseDown, not onClick: the input's blur fires
                            // before click and would close the list first.
                            onMouseDown={(e) => { e.preventDefault(); acceptAutocomplete(item); }}
                            onMouseEnter={() => setAcIndex(i)}
                          >
                            {item}
                          </li>
                        ))}
                      </ul>
                    )}
                  </div>
                )}
              </FormField>

              {expression.trim() && (
                <div className={`validation-status ${isValid ? 'valid' : 'invalid'}`} role="status">
                  {isValid ? <CheckCircle size={16} /> : <AlertCircle size={16} />}
                  {validationMsg || 'Checking…'}
                </div>
              )}

              {isValid && unknownVars.length > 0 && (
                <div className="validation-status warning" role="status">
                  <AlertCircle size={16} />
                  <span>
                    Unknown channel{unknownVars.length > 1 ? 's' : ''}:{' '}
                    <strong>{unknownVars.join(', ')}</strong> — will read 0 at runtime
                  </span>
                </div>
              )}

              {preview && isValid && (
                <div className="math-preview" role="status">
                  <span className="math-preview-value">
                    {preview.value !== null
                      ? `= ${formatValue(preview.value)}${units.trim() ? ` ${units.trim()}` : ''}`
                      : '= —'}
                  </span>
                  <span className="math-preview-inputs">
                    {preview.value !== null && preview.inputs.length > 0
                      ? preview.inputs
                          .map(([k, v]) => `${k}=${v === null ? 'n/a' : formatValue(v)}`)
                          .join('  ')
                      : (preview.note ?? 'connect to an ECU for a live value')}
                  </span>
                </div>
              )}

              <div className="editor-actions">
                <Button
                  variant="primary"
                  onClick={handleSave}
                  disabled={!isValid || !name.trim() || !isDirty}
                  leadingIcon={<Save size={14} />}
                >
                  Save Channel
                </Button>
                {editingId !== NEW_CHANNEL && (
                  <Button
                    variant="danger"
                    onClick={() => handleDelete(editingId)}
                    leadingIcon={<Trash2 size={14} />}
                  >
                    Delete
                  </Button>
                )}
                <span className="editor-actions-spacer" />
                <Button
                  variant="secondary"
                  onClick={handleExport}
                  disabled={channels.length === 0}
                  title="Export all channels to JSON"
                  aria-label="Export all channels to JSON"
                >
                  <Download size={14} />
                </Button>
                <Button
                  variant="secondary"
                  onClick={() => fileImportRef.current?.click()}
                  title="Import channels from JSON"
                  aria-label="Import channels from JSON"
                >
                  <Upload size={14} />
                </Button>
                <input
                  ref={fileImportRef}
                  type="file"
                  accept="application/json,.json"
                  style={{ display: 'none' }}
                  aria-label="Import channels file"
                  onChange={(e) => {
                    const f = e.target.files?.[0];
                    if (f) void handleImportFile(f);
                    e.target.value = ''; // allow re-selecting the same file
                  }}
                />
              </div>

              <div className="formula-help">
                <h4>Formula Reference</h4>
                <ul>
                  <li>Use channel names: <code>rpm</code>, <code>map</code>, <code>tps</code>, <code>clt</code></li>
                  <li>Basic operators: <code>+</code>, <code>-</code>, <code>*</code>, <code>/</code>, <code>%</code></li>
                  <li>Comparison: <code>&gt;</code>, <code>&lt;</code>, <code>==</code> (returns 1.0 or 0.0)</li>
                  <li>Functions: <code>sin(x)</code>, <code>cos(x)</code>, <code>min(a,b)</code>, <code>max(a,b)</code></li>
                  <li>Logic: <code>(conditions) ? 1 : 0</code> for simple logic</li>
                </ul>
              </div>
            </div>
          )}
        </div>
      </Dialog.Body>

      <Dialog.Footer>
        <Button variant="secondary" onClick={onClose}>Close</Button>
      </Dialog.Footer>
    </Dialog>
  );
}
