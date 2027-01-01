// A made-up disk with deep folders and thousands of small files, laid out the way the app lays one out.
import type { Age, ItemRow, Tile } from '../src/contracts'
import { GB, NOW } from '../src/fakeApi'

interface Node { name: string; path: string; bytes: number; age: Age; kids: Node[] | null }

let seed = 7
const random = () => (seed = (seed * 48271) % 2147483647) / 2147483647
const ages: Age[] = ['recent', 'months', 'half_year', 'year']
const pick = <T,>(list: T[]) => list[Math.floor(random() * list.length)]!

const TOP: [string, number, string[]][] = [
  ['Users', 64, ['dev', 'Public']], ['Windows', 22, ['WinSxS', 'System32', 'Installer', 'SysWOW64']],
  ['Program Files', 16, ['Microsoft Office', 'Docker', 'Git', 'nodejs']], ['Program Files (x86)', 11, ['Microsoft', 'Steam']],
  ['ProgramData', 6, ['Package Cache', 'Microsoft']], ['pagefile.sys', 4, []],
]
const NAMES = ['AppData', 'Local', 'Roaming', 'node_modules', 'Documents', 'Downloads', 'cache', 'Packages', 'src', 'build', 'Videos', 'models', 'lib', 'assets']

function folder(name: string, path: string, bytes: number, depth: number, age: Age, names?: string[]): Node {
  const count = depth > 5 ? 0 : names?.length ?? (bytes > GB ? 4 + Math.floor(random() * 5) : bytes > GB / 20 ? 3 + Math.floor(random() * 8) : 0)
  const kids: Node[] = []
  if (count) {
    const weights = Array.from({ length: count }, () => random() ** 2 + 0.05)
    const total = weights.reduce((a, b) => a + b, 0) / 0.7
    weights.forEach((weight, i) => {
      const child = names?.[i] ?? `${pick(NAMES)}-${i}`
      kids.push(folder(child, `${path}\\${child}`, (bytes * weight) / total, depth + 1, random() < 0.7 ? age : pick(ages)))
    })
  }
  // What the subfolders leave is many files, a few large and most tiny.
  let left = bytes - kids.reduce((a, k) => a + k.bytes, 0)
  const files = depth > 1 ? 20 + Math.floor(random() * 60) : 6
  for (let i = 0; i < files && left > 0; i++) {
    const take = i === files - 1 ? left : left * (random() < 0.15 ? 0.3 : 0.06)
    left -= take
    const file = `${pick(['data', 'setup', 'index', 'image', 'pack', 'video', 'core'])}-${i}.${pick(['dll', 'exe', 'js', 'rs', 'mp4', 'jpg', 'zip', 'msi', 'pdf', 'db', 'vhdx'])}`
    kids.push({ name: file, path: `${path}\\${file}`, bytes: take, age: random() < 0.75 ? age : pick(ages), kids: null })
  }
  return { name, path, bytes, age, kids }
}

const root: Node = {
  name: 'C:\\', path: 'C:', bytes: 0, age: 'recent',
  kids: TOP.map(([name, gb, names]) => names.length
    ? folder(name, `C:\\${name}`, gb * GB, 1, pick(ages), names)
    : { name, path: `C:\\${name}`, bytes: gb * GB, age: 'recent' as Age, kids: null }),
}
root.bytes = root.kids!.reduce((a, k) => a + k.bytes, 0)

function find(path: string): Node {
  let node = root
  const parts = path.replace(/\\+$/, '').split('\\').slice(1)
  for (const part of parts) node = node.kids?.find((k) => k.name === part) ?? node
  return node
}

export function children(path: string): ItemRow[] {
  return (find(path).kids ?? []).map((k) => ({
    path: k.path, is_dir: k.kids !== null, allocated: k.bytes, logical: k.bytes, items: k.kids?.length ?? 1,
    last_changed: NOW - ages.indexOf(k.age) * 120 * 86400, is_link: false, is_hard_linked: false, is_cloud_only: false,
  }))
}

export function treemap(path: string, width: number, height: number): Tile[] {
  const out: Tile[] = []
  const emit = (node: Node, x: number, y: number, w: number, h: number, depth: number) => {
    const tile: Tile = { path: depth === 0 && node === root ? 'C:\\' : node.path, name: node.name, x, y, w, h, depth, is_dir: node.kids !== null, expanded: false, allocated: node.bytes, age: node.age }
    out.push(tile)
    const header = depth >= 1 && depth <= 3 && w >= 90 && h >= 60 ? 20 : 0
    const inner = { x: x + 1, y: y + 1 + header, w: w - 2, h: h - 2 - header }
    if (!node.kids || inner.w <= 0 || inner.h <= 0) return
    const before = out.length
    squarify([...node.kids].sort((a, b) => b.bytes - a.bytes), inner, depth + 1)
    tile.expanded = out.length > before
  }
  const squarify = (items: Node[], box: { x: number; y: number; w: number; h: number }, depth: number) => {
    const total = items.reduce((a, n) => a + n.bytes, 0)
    const scale = (box.w * box.h) / total
    const worst = (row: number[], side: number) => {
      const sum = row.reduce((a, b) => a + b, 0)
      return Math.max((side * side * Math.max(...row)) / (sum * sum), (sum * sum) / (side * side * Math.min(...row)))
    }
    for (let i = 0; i < items.length && box.w > 0 && box.h > 0;) {
      const side = Math.min(box.w, box.h)
      const row = [items[i]!.bytes * scale]
      while (i + row.length < items.length && worst([...row, items[i + row.length]!.bytes * scale], side) <= worst(row, side)) row.push(items[i + row.length]!.bytes * scale)
      const across = box.w < box.h
      const thick = Math.min(row.reduce((a, b) => a + b, 0) / side, across ? box.h : box.w)
      let at = 0
      row.forEach((area, k) => {
        const length = k === row.length - 1 ? side - at : area / thick
        if (length * thick >= 64) emit(items[i + k]!, across ? box.x + at : box.x, across ? box.y : box.y + at, across ? length : thick, across ? thick : length, depth)
        at += length
      })
      i += row.length
      if (across) { box.y += thick; box.h -= thick } else { box.x += thick; box.w -= thick }
    }
  }
  emit(find(path), 0, 0, width, height, 0)
  return out
}
