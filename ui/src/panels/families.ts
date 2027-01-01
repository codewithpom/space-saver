/** Which tools a finding belongs to, for its color. */
const FAMILIES = [
  { id: 'js', name: 'JavaScript', test: /^(node-modules$|npm-|npx-|pnpm-)/ },
  { id: 'python', name: 'Python', test: /^(uv-|pip-|python-)/ },
  { id: 'rust', name: 'Rust', test: /^(rust-|cargo-)/ },
  { id: 'temp', name: 'Temporary files', test: /temp/ },
  { id: 'other', name: 'Other tools', test: /(?:)/ },
] as const

export const familyOf = (recipeId: string) => FAMILIES.find((f) => f.test.test(recipeId))!
