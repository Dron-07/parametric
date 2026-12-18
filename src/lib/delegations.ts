import type { Delegation } from './types';

export function isDelegationPending({ status }: Delegation): boolean {
  return status === 'queued' || status === 'running';
}
