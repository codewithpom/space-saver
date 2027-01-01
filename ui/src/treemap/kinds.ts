export type Kind = 'media' | 'code' | 'archive' | 'document' | 'system' | 'other'
export type ColorBy = 'type' | 'age'

export const KIND_NAMES: Record<Kind, string> = {
  media: 'Media',
  code: 'Code',
  archive: 'Archives and installers',
  document: 'Documents and data',
  system: 'Programs and system',
  other: 'Other',
}

const EXTENSIONS: Record<Exclude<Kind, 'other'>, string> = {
  media: 'mp4 mkv mov avi webm wmv m4v mp3 wav flac aac ogg m4a jpg jpeg png gif webp bmp tif tiff heic raw psd svg ico',
  code: 'js jsx ts tsx mjs cjs map rs py pyc java class c cc cpp h hpp cs go rb php swift kt lua sh ps1 bat cmd html css scss vue json toml yaml yml wasm',
  archive: 'zip 7z rar tar gz tgz bz2 xz zst iso img cab msi msix appx msixbundle appxbundle nupkg whl jar crate deb rpm',
  document: 'pdf doc docx xls xlsx ppt pptx odt rtf txt md csv tsv xml log db sqlite sqlite3 parquet dat pst ost',
  system: 'exe dll sys drv ocx mui cat inf lib obj o pdb so dylib winmd pyd node efi',
}

const BY_EXTENSION = new Map(
  (Object.entries(EXTENSIONS) as [Kind, string][]).flatMap(([kind, list]) => list.split(' ').map((ext) => [ext, kind] as const)),
)

export function kindOf(name: string): Kind {
  const dot = name.lastIndexOf('.')
  return (dot > 0 && BY_EXTENSION.get(name.slice(dot + 1).toLowerCase())) || 'other'
}
