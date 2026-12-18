import { formatNumber } from '../lib/format';
import './ContextRing.css';

interface ContextRingProps {
  contextTokens: number | undefined;
  ctxSize: number | null;
}

export function ContextRing({ contextTokens, ctxSize }: ContextRingProps) {
  const hasData = contextTokens != null && Number.isFinite(contextTokens)
    && ctxSize != null && Number.isFinite(ctxSize) && ctxSize > 0;
  const progress = hasData ? Math.min(1, Math.max(0, contextTokens / ctxSize)) : 0;
  const level = progress > .85 ? 'critical' : progress >= .6 ? 'warning' : 'normal';
  const summary = hasData ? `Contexto: ${Math.round(progress * 100)} %` : 'Contexto: sin datos todavía';
  const tokens = hasData ? `${formatNumber(contextTokens)} de ${formatNumber(ctxSize)} tokens` : null;
  const warning = level === 'critical' ? 'Casi lleno: empieza un chat nuevo pronto' : null;

  return (
    <div className="context-ring">
      <button type="button" className="context-ring__target"
        aria-label={[summary, tokens, warning].filter(Boolean).join('. ')}>
        <svg width="16" height="16" viewBox="0 0 16 16" fill="none" strokeWidth="2" aria-hidden="true">
          <circle cx="8" cy="8" r="7" stroke="var(--border-strong)"/>
          <circle className={`context-ring__progress context-ring__progress--${level}`}
            cx="8" cy="8" r="7" pathLength="100" strokeLinecap="round" strokeDasharray="100 100"
            transform="rotate(-90 8 8)" style={{ strokeDashoffset: 100 * (1 - progress), opacity: progress > 0 ? 1 : 0 }}/>
        </svg>
      </button>
      <div className="context-ring__tooltip" aria-hidden="true">
        <div>{summary}</div>
        {tokens && <div className="context-ring__tokens">{tokens}</div>}
        {warning && <div className="context-ring__warning">{warning}</div>}
      </div>
    </div>
  );
}
