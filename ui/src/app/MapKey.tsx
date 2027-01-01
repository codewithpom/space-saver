import { KIND_NAMES, type ColorBy } from '../treemap/kinds'

const AGES = [
  ['recent', 'Last 30 days'],
  ['months', '1 to 6 months'],
  ['half-year', '6 to 12 months'],
  ['year', 'Over a year'],
] as const

/** Chooses what the map's colors mean, and says what each one stands for. */
export function MapKey({ colorBy, onChange }: { colorBy: ColorBy; onChange: (next: ColorBy) => void }) {
  const entries = colorBy === 'age'
    ? AGES.map(([token, name]) => [`--tile-${token}`, name] as const)
    : [...Object.entries(KIND_NAMES).map(([kind, name]) => [`--kind-${kind}`, name] as const), ['--kind-folder', 'Folders'] as const]
  return (
    <div className="mapkey">
      <div role="radiogroup" aria-label="Color by" className="segmented">
        {(['type', 'age'] as const).map((value) => (
          <label key={value}>
            <input type="radio" name="color-by" checked={colorBy === value} onChange={() => onChange(value)} />
            <span>{value === 'type' ? 'Type' : 'Age'}</span>
          </label>
        ))}
      </div>
      <ul aria-label="Map colors" className="legend">
        {entries.map(([token, name]) => (
          <li key={token}>
            <span className="swatch" style={{ background: token === '--kind-folder' ? 'var(--hoods)' : `var(${token})` }} aria-hidden="true" />
            {name}
          </li>
        ))}
      </ul>
    </div>
  )
}
