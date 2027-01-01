/** `C:\Users\dev` goes up to `C:\Users`, and a drive root stays where it is. */
export function parentOf(path: string): string {
  const trimmed = path.replace(/\\+$/, '')
  const cut = trimmed.lastIndexOf('\\')
  if (cut < 0) return `${trimmed}\\`
  const parent = trimmed.slice(0, cut)
  return parent.endsWith(':') ? `${parent}\\` : parent
}

/** The folder itself and every folder above it, outermost first. */
export function crumbs(path: string): { name: string; path: string }[] {
  const parts = path.split('\\').filter(Boolean)
  return parts.map((name, i) => ({ name, path: i === 0 ? `${name}\\` : parts.slice(0, i + 1).join('\\') }))
}

export function isInside(path: string, folder: string): boolean {
  const norm = (p: string) => p.replace(/\\+$/, '').toLowerCase()
  const [a, b] = [norm(path), norm(folder)]
  return a === b || a.startsWith(`${b}\\`)
}

export const driveOf = (path: string) => path.slice(0, 2).toUpperCase()
