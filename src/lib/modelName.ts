const formatToken = /^(?:UD|K|M|S|L|XS|XL|F16|BF16|F32|GGUF)$/i;
const quantizationToken = /^(?:Q|IQ)\d/i;
const moeToken = /^A\d+B$/i;

export function shortModelName(name: string): string {
  return name
    .replace(/\.gguf$/i, '')
    .replace(/[-_]\d{5}[-_]of[-_]\d{5}$/i, '')
    .split(/[-_]+/)
    .filter(token => token && !formatToken.test(token) && !quantizationToken.test(token) && !moeToken.test(token))
    .join(' ');
}
