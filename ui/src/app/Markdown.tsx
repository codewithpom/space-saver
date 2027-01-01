import type { ReactNode } from 'react'

/** Bold and inline code; a link keeps its words only. Everything else stays as written. */
function inline(text: string): ReactNode[] {
  return text.replace(/\[([^\]]*)\]\([^)]*\)/g, '$1').split(/(\*\*[^*]+\*\*|`[^`]+`)/).map((part, i) => {
    if (part.length > 4 && part.startsWith('**') && part.endsWith('**')) return <strong key={i}>{inline(part.slice(2, -2))}</strong>
    if (part.length > 2 && part.startsWith('`') && part.endsWith('`')) return <code key={i}>{part.slice(1, -1)}</code>
    return part
  })
}

const ITEM = /^\s*([-*]|\d+[.)])\s+/
const ROW = /^\s*\|/
const RULE = /^[\s|:-]*-[\s|:-]*$/

const cells = (row: string) => row.trim().replace(/^\||\|$/g, '').split('|').map((c) => c.trim())

/** The small part of Markdown that answers use, built from React elements only. */
export function Markdown({ text }: { text: string }) {
  const blocks: ReactNode[] = []
  const lines = text.split('\n')
  for (let i = 0; i < lines.length; ) {
    const line = lines[i]!
    const key = blocks.length
    if (!line.trim()) i++
    else if (ROW.test(line) && RULE.test(lines[i + 1] ?? '')) {
      // A table does not fit the side panel: each row becomes a short card.
      const headers = cells(line)
      const cards: ReactNode[] = []
      for (i += 2; i < lines.length && ROW.test(lines[i]!); i++) {
        const [title = '', ...values] = cells(lines[i]!)
        cards.push(
          <li key={i}>
            <strong>{inline(title)}</strong>
            {values.map((v, n) => v && <div key={n}>{headers[n + 1] ? `${headers[n + 1]}: ` : ''}{inline(v)}</div>)}
          </li>,
        )
      }
      blocks.push(<ul key={key} className="cards">{cards}</ul>)
    }
    else if (line.startsWith('```')) {
      const code: string[] = []
      for (i++; i < lines.length && !lines[i]!.startsWith('```'); i++) code.push(lines[i]!)
      i++
      blocks.push(<pre key={key}><code>{code.join('\n')}</code></pre>)
    } else if (ITEM.test(line)) {
      const ordered = /^\s*\d/.test(line)
      const start = ordered ? parseInt(line, 10) : undefined
      const items: ReactNode[] = []
      for (; i < lines.length && ITEM.test(lines[i]!) && /^\s*\d/.test(lines[i]!) === ordered; i++) items.push(<li key={i}>{inline(lines[i]!.replace(ITEM, ''))}</li>)
      blocks.push(ordered ? <ol key={key} start={start}>{items}</ol> : <ul key={key}>{items}</ul>)
    } else if (/^#{1,6}\s/.test(line)) {
      blocks.push(<p key={key}><strong>{inline(line.replace(/^#+\s+/, ''))}</strong></p>)
      i++
    } else {
      const paragraph = [line]
      for (i++; i < lines.length && lines[i]!.trim() && !ITEM.test(lines[i]!) && !ROW.test(lines[i]!) && !/^(```|#{1,6}\s)/.test(lines[i]!); i++) paragraph.push(lines[i]!)
      blocks.push(<p key={key}>{inline(paragraph.join('\n'))}</p>)
    }
  }
  return <>{blocks}</>
}
