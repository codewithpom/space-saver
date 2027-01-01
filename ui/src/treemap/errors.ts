/** Rejections from the app are `{ code, message }`. */
export function errorText(error: unknown): string {
  if (typeof error === 'object' && error && 'message' in error && typeof error.message === 'string') return error.message
  return typeof error === 'string' ? error : 'Something went wrong. Try again.'
}
