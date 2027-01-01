import type { Api } from '../contracts'
import type { ColorBy } from './kinds'
import { MapView } from './MapView'
import { TreeList } from './TreeList'
import './treemap.css'

export interface TreemapProps {
  api: Api
  root: string
  selected: ReadonlySet<string>
  highlighted: ReadonlySet<string>
  listView: boolean
  onOpen(path: string): void
  onUp(): void
  onToggle(path: string): void
  colorBy?: ColorBy
  /** Warms folders and the ground behind the map, to suit the chosen look. */
  tint?: string
  /** Colors of the top-level folders, from the chosen look. */
  hoods?: readonly string[]
}

export function Treemap(props: TreemapProps) {
  return props.listView ? <TreeList key={props.root} {...props} /> : <MapView {...props} />
}
