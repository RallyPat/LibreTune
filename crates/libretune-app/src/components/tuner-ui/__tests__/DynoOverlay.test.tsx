/**
 * The Dyno Data overlay opens on top of the app and closes the way a dialog
 * does.
 *
 * Regression: the panel used to render in normal document flow, after the
 * app's content, with no positioning - one full viewport below the visible
 * area, and unreachable because the body does not scroll. "Tools > Dyno
 * Data" appeared to do nothing. The overlay is now mounted inside a fixed
 * backdrop, which is what these tests pin.
 */
import { render, screen, fireEvent } from '@testing-library/react';
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import fs from 'node:fs';
import path from 'node:path';

const invokeMock = vi.fn();
vi.mock('@tauri-apps/api/core', () => ({ invoke: (...args: unknown[]) => invokeMock(...args) }));

import DynoOverlay from '../DynoOverlay';

/** The stylesheet's text, read from disk so the assertion does not depend on
 *  how the test runner chooses to represent a CSS import. */
const overlayCss = fs.readFileSync(
  path.resolve(__dirname, '../DynoOverlay.css'),
  'utf8'
);

const panel = () => document.querySelector('.dyno-overlay-panel') as HTMLElement | null;
const backdrop = () => document.querySelector('.dyno-overlay-backdrop') as HTMLElement | null;

describe('DynoOverlay', () => {
  beforeEach(() => {
    invokeMock.mockReset();
    // jsdom has no canvas 2D context; the chart effect bails out on that.
    HTMLCanvasElement.prototype.getContext = vi.fn(() => null) as unknown as typeof HTMLCanvasElement.prototype.getContext;
  });
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('renders nothing while closed', () => {
    const { container } = render(<DynoOverlay isOpen={false} onClose={() => {}} />);
    expect(container.firstChild).toBeNull();
  });

  it('mounts the panel inside a fixed, viewport-covering backdrop', () => {
    render(<DynoOverlay isOpen onClose={() => {}} />);
    const b = backdrop();
    const p = panel();
    expect(b, 'the overlay must be wrapped in a backdrop').not.toBeNull();
    expect(p, 'the panel must render').not.toBeNull();
    expect(b!.contains(p!), 'the panel must live inside the backdrop').toBe(true);

    // The CSS is what actually puts it on screen; assert on the rule, not on
    // jsdom's (non-)layout.
    const rule = overlayCss.match(/\.dyno-overlay-backdrop\s*\{([^}]*)\}/);
    expect(rule, 'the backdrop rule must exist').not.toBeNull();
    const body = rule![1];
    expect(body).toMatch(/position\s*:\s*fixed/);
    expect(body).toMatch(/inset\s*:\s*0/);
    expect(body).toMatch(/z-index\s*:\s*\d+/);

    // A real dialog, for assistive tech and for focus handling.
    expect(p!.getAttribute('role')).toBe('dialog');
    expect(p!.getAttribute('aria-modal')).toBe('true');
  });

  it('has a concrete size rather than 100% of an unsized parent', () => {
    render(<DynoOverlay isOpen onClose={() => {}} />);
    const rule = overlayCss.match(/\.dyno-overlay-panel\s*\{([^}]*)\}/);
    expect(rule).not.toBeNull();
    expect(rule![1]).toMatch(/width\s*:\s*min\(/);
    expect(rule![1]).toMatch(/height\s*:\s*min\(/);
  });

  it('shows its header, import button and empty-state prompt when opened', () => {
    render(<DynoOverlay isOpen onClose={() => {}} />);
    expect(screen.getByRole('dialog', { name: /dyno data/i })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /import csv/i })).toBeInTheDocument();
    expect(screen.getByText(/import a dyno csv file to get started/i)).toBeInTheDocument();
  });

  it('closes from the close button', () => {
    const onClose = vi.fn();
    render(<DynoOverlay isOpen onClose={onClose} />);
    fireEvent.click(screen.getByRole('button', { name: /close dyno data/i }));
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('closes when the backdrop is clicked, but not when the panel is', () => {
    const onClose = vi.fn();
    render(<DynoOverlay isOpen onClose={onClose} />);

    // A click inside the panel must not close it.
    fireEvent.click(panel()!);
    expect(onClose).not.toHaveBeenCalled();

    // A click on the backdrop itself must.
    fireEvent.click(backdrop()!);
    expect(onClose).toHaveBeenCalledTimes(1);
  });
});
