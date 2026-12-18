import type { CSSProperties } from 'react';
import type { ModelStatus, DelegationStatus } from '../lib/types';
import './StatusDot.css';
export function StatusDot({ status, size = 8 }: { status: ModelStatus | DelegationStatus | 'busy'; size?: number }) {
  const style = { '--status-dot-size': `${size}px` } as CSSProperties;
  return <span aria-label={status} className={`status-dot status-dot--${status}`} style={style}/>;
}
