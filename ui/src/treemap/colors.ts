import type { Age } from '../contracts'
import type { Kind } from './kinds'

// Mirrors tokens.css: the canvases cannot use CSS variables directly.
const TILE: Record<Age | 'selected', { fill: string; label: string }> = {
  recent: { fill: '#27455e', label: '#ffffff' },
  months: { fill: '#35617f', label: '#ffffff' },
  half_year: { fill: '#8dbbd3', label: '#13212e' },
  year: { fill: '#cfe6f2', label: '#13212e' },
  selected: { fill: '#f5b14c', label: '#13212e' },
}
export interface Theme {
  bg: string
  text: string
  /** Fills by kind of file; `folder` is for folders that are not opened. */
  kinds: Record<Kind | 'folder', string>
  /** Folder colors, one for each top-level folder shown, taken in turn. */
  hoods?: string[]
}
export const THEME: { dark: Theme; light: Theme } = {
  dark: {
    bg: '#0e1722', text: '#e8f0f7',
    kinds: { media: '#7a60c0', code: '#2f7d61', archive: '#a94b6e', document: '#2c7d92', system: '#4267a8', other: '#566678', folder: '#3d4b5a' },
  },
  light: {
    bg: '#f4f8fb', text: '#13212e',
    kinds: { media: '#ab95e4', code: '#63bd9a', archive: '#e28ba8', document: '#68bccf', system: '#82a2dc', other: '#d8d0e0', folder: '#c9bfd3' },
  },
}

/** The theme with its ground and quiet folders leaning toward the look. Kinds keep their own hues. */
export function tinted(mode: keyof typeof THEME, tint?: string, hoods?: readonly string[]): Theme {
  const base = THEME[mode]
  if (!tint) return base
  const lean = (hex: string, amount: number) => hex6(mix(rgb(hex), rgb(tint), amount))
  // Neighborhoods stay gentler than the kinds: paler on light, deeper on dark.
  const soft = (hue: string) => hex6(mix(rgb(hue), rgb(mode === 'dark' ? '#1c1626' : '#ffffff'), mode === 'dark' ? 0.54 : 0.58))
  return {
    ...base,
    bg: lean(base.bg, mode === 'dark' ? 0.12 : 0.07),
    kinds: { ...base.kinds, other: lean(base.kinds.other, 0.25), folder: lean(base.kinds.folder, mode === 'dark' ? 0.35 : 0.2) },
    hoods: hoods?.map(soft),
  }
}

const hex6 = (c: Rgb) => `#${c.map((v) => Math.round(v * 255).toString(16).padStart(2, '0')).join('')}`

export function tileColors(age: Age, selected: boolean): { fill: string; label: string } {
  return { ...TILE[selected ? 'selected' : age] }
}

export type Rgb = [number, number, number]

export function rgb(hex: string): Rgb {
  const n = parseInt(hex.slice(1), 16)
  return [((n >> 16) & 255) / 255, ((n >> 8) & 255) / 255, (n & 255) / 255]
}

function luminance(color: Rgb): number {
  const [r, g, b] = color.map((c) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4)) as Rgb
  return 0.2126 * r + 0.7152 * g + 0.0722 * b
}

export function contrast(a: Rgb, b: Rgb): number {
  const [x, y] = [luminance(a), luminance(b)]
  return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05)
}

/** A fill and the label color that reads on it at 4.5:1 or better. Mid tones are pushed away from the label. */
export function readable(fill: Rgb): { fill: Rgb; label: string } {
  const label = contrast(fill, rgb(TILE.recent.label)) >= contrast(fill, rgb(TILE.year.label)) ? TILE.recent.label : TILE.year.label
  const away: Rgb = label === TILE.recent.label ? [0, 0, 0] : [1, 1, 1]
  let out = fill
  while (contrast(out, rgb(label)) < 4.5) out = mix(out, away, 0.05)
  return { fill: out, label }
}

export function mix(a: Rgb, b: Rgb, amount: number): Rgb {
  return [a[0] + (b[0] - a[0]) * amount, a[1] + (b[1] - a[1]) * amount, a[2] + (b[2] - a[2]) * amount]
}
