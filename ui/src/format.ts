const UNITS = ['B', 'KB', 'MB', 'GB', 'TB']

/** 1.3 GB, 400 MB, 12 KB. One decimal only below 10 of a GB or larger unit, or when it is not zero. */
export function size(bytes: number): string {
  let n = Math.max(0, bytes)
  let u = 0
  while (n >= 1024 && u < UNITS.length - 1) { n /= 1024; u++ }
  const digits = u >= 3 ? 1 : 0
  return `${n.toFixed(digits).replace(/\.0$/, '')} ${UNITS[u]}`
}

export function day(seconds: number): string {
  return new Date(seconds * 1000).toLocaleDateString(undefined, { day: 'numeric', month: 'short', year: 'numeric' })
}

export function baseName(path: string): string {
  return path.replace(/\\+$/, '').split('\\').pop() || path
}

export const count = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`
