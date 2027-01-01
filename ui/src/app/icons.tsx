const PATHS = {
  list: 'M5.5 4h8M5.5 8h8M5.5 12h8M2.5 4h.01M2.5 8h.01M2.5 12h.01',
  grew: 'M2 12l4-4 3 3 5-6M10 5h4v4',
  history: 'M2.5 8a5.5 5.5 0 1 0 1.6-3.9L2.5 5.5M2.5 2.5v3h3M8 5v3.2l2.2 1.3',
  claude: 'M6 2.5v3M10 2.5v3M4.5 5.5h7v2a3.5 3.5 0 0 1-7 0zM8 11v3',
  ask: 'M2.5 3h11v8H7l-3.5 2.8V11h-1zM5.5 7h.01M8 7h.01M10.5 7h.01',
  look: 'M8 2a6 6 0 1 0 0 12c1.2 0 1.6-.7 1.3-1.6-.3-1 .2-1.9 1.4-1.9h1.5c1.100 0 1.8-.7 1.8-1.8C14 4.8 11.300 2 8 2zM5 7h.01M7.500 4.800h.01M10.500 5.500h.01',
  panel: 'M2.5 3h11v10h-11zM10 3v10',
}

export const Icon = ({ name }: { name: keyof typeof PATHS }) => (
  <svg className="icon" viewBox="0 0 16 16" width="16" height="16" aria-hidden="true" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round">
    <path d={PATHS[name]} />
  </svg>
)
