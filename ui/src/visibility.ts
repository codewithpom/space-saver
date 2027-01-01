/** Runs `task` now, or once when a hidden window is shown again, however often it was asked for. */
export function whenShown(task: () => void) {
  let owed = false
  const shown = () => {
    if (document.hidden || !owed) return
    owed = false
    task()
  }
  document.addEventListener('visibilitychange', shown)
  return {
    run() {
      if (document.hidden) owed = true
      else task()
    },
    stop() {
      document.removeEventListener('visibilitychange', shown)
    },
  }
}
