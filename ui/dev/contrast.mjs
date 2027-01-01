// Worst-case text contrast for every look, over every bloom at full strength and over a white and a black desktop.
// Run in ui: node dev/contrast.mjs
import { blend, LOOKS, customLook, parse, ratio, surfaces } from '../src/app/looks.ts'

const samples = ['#ff0000', '#ffff00', '#00ff00', '#0000ff', '#f5b14c', '#808080', '#000000', '#ffffff']
const looks = { ...LOOKS, ...Object.fromEntries(samples.map((c) => [`custom ${c}`, customLook(c)])) }
const AMBER = '#f5b14c'
const apart = (a, b) => Math.hypot(...parse(a).map((v, i) => v - parse(b)[i]))
let failed = 0
for (const [name, look] of Object.entries(looks)) {
  for (const mode of ['dark', 'light']) {
    const s = surfaces(look, mode)
    const { accent, onAccent, blooms } = look[mode]
    // The blooms at full strength and in between: color only, and while the window moves.
    const colors = blooms.flatMap((a, i) => [a, ...blooms.slice(i + 1).map((b) => blend(a, b, 0.5))])
    const grounds = [s.bg, ...colors]
    for (const desktop of ['#ffffff', '#000000']) {
      grounds.push(blend(desktop, s.bg, s.tintAlpha), ...colors.map((c) => blend(desktop, c, s.cover)))
    }
    const panels = grounds.map((g) => blend(g, s.glass, s.glassAlpha))
    const hover = panels.map((p) => blend(p, s.text, mode === 'dark' ? 0.09 : 0.06))
    const worst = (color, on) => Math.min(...on.map((g) => ratio(color, g)))
    const text = Math.min(...[s.text, s.textSoft, s.done, s.problem].map((c) => worst(c, [...panels, ...hover, s.solid])))
    const button = ratio(onAccent, accent)
    const ring = worst(accent, panels)
    // The accent must not pass for the problem color or for "selected".
    const distinct = Math.min(apart(accent, s.problem), apart(accent, AMBER))
    const ok = text >= 4.5 && button >= 4.5 && ring >= 3 && distinct >= 0.25
    if (!ok) failed++
    console.log(`${ok ? 'ok  ' : 'FAIL'} ${name.padEnd(16)} ${mode.padEnd(5)} text ${text.toFixed(2)}  on accent ${button.toFixed(2)}  focus ring ${ring.toFixed(2)}  distinct ${distinct.toFixed(2)}`)
  }
}
process.exitCode = failed ? 1 : 0
