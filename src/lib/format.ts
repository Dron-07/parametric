const numbers = new Intl.NumberFormat('es-ES');
const fixedDecimals = {
  0: new Intl.NumberFormat('es-ES', { maximumFractionDigits: 0 }),
  1: new Intl.NumberFormat('es-ES', { minimumFractionDigits: 1, maximumFractionDigits: 1 }),
  2: new Intl.NumberFormat('es-ES', { minimumFractionDigits: 2, maximumFractionDigits: 2 }),
};

export function formatNumber(value: number, decimals?: keyof typeof fixedDecimals): string {
  return (decimals === undefined ? numbers : fixedDecimals[decimals]).format(value);
}

export function elapsedDays(from: number, to: number): number {
  return Math.floor((to - from) / 86_400_000);
}
