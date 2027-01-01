/** The colors of every look. No imports, so that dev/contrast.mjs can load it as it is. */
export type Mode = 'dark' | 'light'
export type LookId = 'sunset' | 'candy' | 'ocean' | 'meadow' | 'grape' | 'calm' | 'custom'

interface Colors { accent: string; onAccent: string; blooms: [string, string, string, string] }
export interface Look {
  /** Warms the neutral surfaces, folder frames and unopened folders. Kept away from amber. */
  tint: string
  /** One gentle hue for each top-level folder on the map. None is near amber. */
  hoods: [string, string, string, string]
  dark: Colors
  light: Colors
}

const DARK_INK = '#160f1c'
const WHITE = '#ffffff'

const look = (tint: string, hoods: Look['hoods'], darkAccent: string, lightAccent: string, dark: Colors['blooms'], light: Colors['blooms']): Look => ({
  tint,
  hoods,
  dark: { accent: darkAccent, onAccent: DARK_INK, blooms: dark },
  light: { accent: lightAccent, onAccent: WHITE, blooms: light },
})

export const LOOKS: Record<Exclude<LookId, 'custom'>, Look> = {
  sunset: look('#c2508e', ['#ff6b8b', '#d556c8', '#8a6cf0', '#4f8ff0'], '#ff8ed6', '#a81878', ['#ff6f61', '#f0509c', '#8a55e6', '#c9459c'], ['#ff7a5c', '#ff5fae', '#9d6bff', '#f46fc4']),
  candy: look('#9c66cc', ['#ff62ab', '#3aaaf5', '#a56cf5', '#2cc9a8'], '#f0a0ff', '#a91e66', ['#f7559f', '#2f9fef', '#b8a52c', '#c15ad8'], ['#ff6bb0', '#4db8ff', '#ffe23d', '#cf77ff']),
  ocean: look('#2f8ab5', ['#14bfc4', '#4a7cf5', '#2fc98a', '#7a6ce8'], '#63dbe8', '#08606f', ['#0fb5bc', '#2f6fe8', '#2fbd88', '#1d8fd0'], ['#2ed6d6', '#5c92ff', '#55e6a5', '#43bfff']),
  meadow: look('#3b9468', ['#2fb862', '#86c22c', '#2f9fe8', '#17b5a0'], '#93e293', '#1a6533', ['#28a85a', '#8cb81f', '#2a93dd', '#1fa592'], ['#4fd67c', '#bdee2f', '#55bbff', '#4ddfc0']),
  grape: look('#7a5cd0', ['#8f5cf5', '#e3489f', '#4f70f5', '#c24ad8'], '#c7abff', '#5f36b8', ['#8250f0', '#d63b95', '#4464ee', '#a843cc'], ['#9a6bff', '#ff5cb8', '#6684ff', '#d46cf0']),
  calm: look('#4a72bd', ['#3f7fe8', '#22a8c8', '#6a6fe0', '#4f9fd8'], '#85baff', '#1a58b8', ['#2f6fd8', '#3a92c8', '#5264c4', '#3c7fbf'], ['#79a9ff', '#7ed0f2', '#98a6ff', '#8cc2f6']),
}

export const LOOK_NAMES: Record<LookId, string> = {
  sunset: 'Sunset', candy: 'Candy', ocean: 'Ocean', meadow: 'Meadow', grape: 'Grape', calm: 'Calm', custom: 'Custom',
}

type Triple = [number, number, number]
export const parse = (hex: string): Triple => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255) as Triple
const format = (c: Triple) => `#${c.map((v) => Math.round(Math.min(1, Math.max(0, v)) * 255).toString(16).padStart(2, '0')).join('')}`
export const blend = (a: string, b: string, amount: number) => {
  const [x, y] = [parse(a), parse(b)]
  return format(x.map((v, i) => v + (y[i]! - v) * amount) as Triple)
}

const linear = (c: number) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4)
const gamma = (c: number) => (c <= 0.0031308 ? 12.92 * c : 1.055 * c ** (1 / 2.4) - 0.055)

export function ratio(a: string, b: string): number {
  const lum = (hex: string) => {
    const [r, g, bl] = parse(hex).map(linear) as Triple
    return 0.2126 * r + 0.7152 * g + 0.0722 * bl
  }
  const [x, y] = [lum(a), lum(b)]
  return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05)
}

function toOklch(hex: string): Triple {
  const [r, g, b] = parse(hex).map(linear) as Triple
  const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b)
  const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b)
  const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b)
  const L = 0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s
  const A = 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s
  const B = 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s
  return [L, Math.hypot(A, B), (Math.atan2(B, A) * 180) / Math.PI]
}

function fromOklch(L: number, C: number, h: number): string {
  const A = C * Math.cos((h * Math.PI) / 180)
  const B = C * Math.sin((h * Math.PI) / 180)
  const l = (L + 0.3963377774 * A + 0.2158037573 * B) ** 3
  const m = (L - 0.1055613458 * A - 0.0638541728 * B) ** 3
  const s = (L - 0.0894841775 * A - 1.291485548 * B) ** 3
  return format([
    4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
    -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
    -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s,
  ].map((c) => gamma(Math.max(0, c))) as Triple)
}

/** Moves hues between red and yellow aside: they would pass for the problem color or for "selected". */
function aside(hue: number): number {
  const h = ((hue % 360) + 360) % 360
  return h > 5 && h < 110 ? (h < 55 ? 5 : 110) : h
}

/** A look made from one color: neighbors of its hue for the blooms, and an accent light or dark enough to read. */
export function customLook(color: string): Look {
  const [, chroma, hue] = toOklch(color)
  // A grey stays grey; anything with a hue is made lively enough to see.
  const grey = chroma < 0.02
  const c = grey ? chroma : Math.min(0.17, Math.max(0.12, chroma))
  const turned = (turn: number) => (grey ? hue : aside(hue + turn))
  const blooms = (L: number) => [0, -50, -100, 140].map((turn) => fromOklch(L, c, turned(turn))) as Colors['blooms']
  const accent = (from: number, step: number, ink: string) => {
    let L = from
    let out = fromOklch(L, c, turned(0))
    while (ratio(out, ink) < 7 && L > 0 && L < 1) out = fromOklch((L += step), c, turned(0))
    return out
  }
  return look(blooms(0.55)[0], blooms(0.65), accent(0.72, 0.01, DARK_INK), accent(0.55, -0.01, WHITE), blooms(0.62), blooms(0.76))
}

export const lookOf = (id: LookId, custom: string): Look => (id === 'custom' ? customLook(custom) : LOOKS[id])

export interface Surfaces {
  text: string; textSoft: string; done: string; problem: string
  /** Opaque, behind everything. */
  bg: string
  solid: string
  /** Panels, and how much of them is paint. */
  glass: string; glassAlpha: number
  /** The window's own paint over the desktop, without the colors. */
  tintAlpha: number
  /** How much of the colored background covers the desktop. */
  cover: number
}

/** Neutrals take a little of the look, so that nothing is a cold slate. The blooms stay bright, so panels carry the contrast. */
export function surfaces({ tint }: Look, mode: Mode): Surfaces {
  return mode === 'dark'
    ? {
        text: '#f8f4fa', textSoft: '#ece5f1', done: '#b4f8d4', problem: '#ffdada',
        bg: blend('#1a1520', tint, 0.1), solid: blend('#251f2e', tint, 0.12), glass: blend('#130f1a', tint, 0.14), glassAlpha: 0.66,
        tintAlpha: 0.5, cover: 0.8,
      }
    : {
        text: '#1f1629', textSoft: '#2f2540', done: '#063820', problem: '#6e0f0f',
        bg: blend('#fffaf7', tint, 0.07), solid: blend('#ffffff', tint, 0.03), glass: blend('#ffffff', tint, 0.05), glassAlpha: 0.6,
        tintAlpha: 0.6, cover: 0.8,
      }
}

const alpha = (hex: string, a: number) => `rgb(${parse(hex).map((v) => Math.round(v * 255)).join(' ')} / ${Math.round(a * 100)}%)`

/** Custom properties for both themes; tokens.css picks the set that matches. */
export function lookVars(chosen: Look): Record<string, string> {
  const vars: Record<string, string> = {}
  for (const mode of ['dark', 'light'] as const) {
    const s = surfaces(chosen, mode)
    const c = chosen[mode]
    const set = (name: string, value: string) => { vars[`--${mode}-${name}`] = value }
    set('text', s.text)
    set('text-soft', s.textSoft)
    set('done', s.done)
    set('problem', s.problem)
    set('bg', s.bg)
    set('solid', s.solid)
    set('glass', alpha(s.glass, s.glassAlpha))
    set('window-tint', alpha(s.bg, s.tintAlpha))
    set('cover', String(s.cover))
    // The Folders entry of the map's legend: every neighborhood hue at once.
    set('hoods', `conic-gradient(${chosen.hoods.map((h, i) => `${h} ${i * 25}% ${(i + 1) * 25}%`).join(', ')})`)
    set('accent', c.accent)
    set('on-accent', c.onAccent)
    c.blooms.forEach((bloom, i) => set(`bloom-${i + 1}`, bloom))
  }
  return vars
}
