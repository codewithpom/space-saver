import type { CSSProperties } from 'react'
import { PanelHeader } from '../panels/shared'
import type { Appearance, Background, ThemeChoice } from './appearance'
import { LOOK_NAMES, lookOf, type LookId } from './looks'

const THEMES: [ThemeChoice, string][] = [['system', 'System'], ['light', 'Light'], ['dark', 'Dark']]
const BACKGROUNDS: [Background, string, string][] = [
  ['both', 'Color and desktop', 'Your desktop glows softly through the colors.'],
  ['color', 'Color only', 'Nothing behind the window shows.'],
  ['desktop', 'Desktop only', 'Plain glass, without the colors.'],
]

export function AppearancePanel({ value, onChange, onClose }: { value: Appearance; onChange: (next: Appearance) => void; onClose: () => void }) {
  return (
    <section className="panel appearance" aria-label="Appearance">
      <PanelHeader title="Appearance" back={{ label: 'Back to findings', onClick: onClose }} />
      <fieldset>
        <legend>Look</legend>
        <div className="looks">
          {(Object.keys(LOOK_NAMES) as LookId[]).map((id) => {
            const { blooms } = lookOf(id, value.custom).dark
            const colors = { '--a': blooms[0], '--b': blooms[1], '--c': blooms[2] } as CSSProperties
            return (
              <label key={id} className="look">
                <input type="radio" name="look" checked={value.look === id} onChange={() => onChange({ ...value, look: id })} />
                <span className="look-swatch" style={colors} aria-hidden="true" />
                {LOOK_NAMES[id]}
              </label>
            )
          })}
        </div>
        {value.look === 'custom' && (
          <label className="custom-color">
            Your color
            <input type="color" value={value.custom} onChange={(e) => onChange({ ...value, custom: e.target.value })} />
          </label>
        )}
      </fieldset>
      <fieldset>
        <legend>Theme</legend>
        <div className="segmented">
          {THEMES.map(([id, name]) => (
            <label key={id}>
              <input type="radio" name="theme" checked={value.theme === id} onChange={() => onChange({ ...value, theme: id })} />
              <span>{name}</span>
            </label>
          ))}
        </div>
      </fieldset>
      <fieldset>
        <legend>Background</legend>
        {BACKGROUNDS.map(([id, name, note]) => (
          <label key={id} className="check">
            <input type="radio" name="background" aria-label={name} checked={value.background === id} onChange={() => onChange({ ...value, background: id })} />
            <span>
              {name}
              <small>{note}</small>
            </span>
          </label>
        ))}
      </fieldset>
    </section>
  )
}
