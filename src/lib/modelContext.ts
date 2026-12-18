import { formatNumber } from './format';
import type { ModelInfo } from './types';

export function effectiveModelContext(model: ModelInfo) {
  return model.config.ctxOverride ?? model.scriptCtx ?? model.config.ctxSize;
}

export function formatModelContext(ctx: number) {
  return `${ctx / 1024}K`;
}

export function recommendedContext(model: ModelInfo, options: readonly number[]) {
  if (model.scriptCtx != null) return { value: model.scriptCtx, fromScript: true };

  const candidates = options.filter(size => size <= 16384);
  return { value: candidates.length ? Math.max(...candidates) : null, fromScript: false };
}

export function formatContextMemory(kvBytesPerToken: number | null, ctx: number) {
  if (kvBytesPerToken == null) return null;

  const megabytes = kvBytesPerToken * ctx / 1024 ** 2;
  return megabytes >= 1024
    ? `≈ ${formatNumber(megabytes / 1024, 1)} GB`
    : `≈ ${formatNumber(megabytes, 0)} MB`;
}
