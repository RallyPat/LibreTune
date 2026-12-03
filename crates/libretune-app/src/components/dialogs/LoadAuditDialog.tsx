/**
 * Project-load audit.
 *
 * After a project opens, the backend emits `project:load_audit` with how many
 * errors and warnings the INI parse and tune load produced. Like registered TS,
 * the user is asked whether to review them; the review lists each issue with
 * the INI file, line and text it came from (`get_load_audit`).
 */

import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { useTranslation } from 'react-i18next';
import { Button, Dialog } from '../common';
import './LoadAuditDialog.css';

interface LoadAuditSummary {
  errors: number;
  warnings: number;
}

interface SourceLocation {
  file: string;
  line: number;
  text: string;
}

/** Mirrors `libretune_core::load_audit::LoadIssue`. */
export interface LoadIssue {
  severity: 'error' | 'warning';
  message: string;
  location: SourceLocation | null;
}

export default function LoadAuditDialog() {
  const { t } = useTranslation(['dialog', 'common']);
  const [summary, setSummary] = useState<LoadAuditSummary | null>(null);
  const [issues, setIssues] = useState<LoadIssue[] | null>(null);

  useEffect(() => {
    let unlisten: (() => void) | null = null;
    listen<LoadAuditSummary>('project:load_audit', (event) => {
      setIssues(null);
      const { errors, warnings } = event.payload;
      setSummary(errors + warnings > 0 ? event.payload : null);
    })
      .then((un) => {
        unlisten = un;
      })
      .catch(() => {});
    return () => {
      if (unlisten) unlisten();
    };
  }, []);

  const close = () => {
    setSummary(null);
    setIssues(null);
  };

  const review = async () => {
    try {
      setIssues(await invoke<LoadIssue[]>('get_load_audit'));
    } catch (e) {
      console.error('get_load_audit failed:', e);
      close();
    }
  };

  if (!summary) return null;

  if (!issues) {
    return (
      <Dialog open onClose={close} title={t('loadAudit.title')} size="sm">
        <Dialog.Body>
          <p>{t('loadAudit.prompt', { errors: summary.errors, warnings: summary.warnings })}</p>
        </Dialog.Body>
        <Dialog.Footer>
          <Button variant="secondary" onClick={close}>
            {t('loadAudit.notNow')}
          </Button>
          <Button variant="primary" onClick={review}>
            {t('loadAudit.review')}
          </Button>
        </Dialog.Footer>
      </Dialog>
    );
  }

  const ordered = [...issues].sort((a, b) =>
    a.severity === b.severity ? 0 : a.severity === 'error' ? -1 : 1,
  );

  return (
    <Dialog open onClose={close} title={t('loadAudit.reviewTitle')} size="lg">
      <Dialog.Body className="load-audit">
        <p className="load-audit__counts">
          {t('loadAudit.counts', { errors: summary.errors, warnings: summary.warnings })}
        </p>
        <ul className="load-audit__list">
          {ordered.map((issue, i) => (
            <li key={i} className={`load-audit__item load-audit__item--${issue.severity}`}>
              <div className="load-audit__message">
                <span className="load-audit__severity">
                  {t(issue.severity === 'error' ? 'loadAudit.error' : 'loadAudit.warning')}
                </span>
                {issue.message}
              </div>
              {issue.location && (
                <div className="load-audit__location">
                  <span>
                    [{issue.location.file}:{issue.location.line}]
                  </span>
                  <code>{issue.location.text}</code>
                </div>
              )}
            </li>
          ))}
        </ul>
      </Dialog.Body>
      <Dialog.Footer>
        <Button variant="secondary" onClick={close}>
          {t('common:actions.close')}
        </Button>
      </Dialog.Footer>
    </Dialog>
  );
}
