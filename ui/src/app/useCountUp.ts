import { useEffect, useRef, useState } from 'react'

const DURATION = 900

/** Moves from the figure on screen to the new measured one, or jumps there with reduced motion. */
export function useCountUp(target: number | undefined): number | undefined {
  const [shown, setShown] = useState(target)
  const current = useRef(target)
  useEffect(() => {
    const from = current.current
    const set = (value: number | undefined) => { current.current = value; setShown(value) }
    if (from === undefined || target === undefined || from === target || matchMedia('(prefers-reduced-motion: reduce)').matches) {
      set(target)
      return
    }
    let frame = 0
    let start: number | undefined
    const step = (time: number) => {
      start ??= time
      const p = Math.min(1, (time - start) / DURATION)
      set(p === 1 ? target : from + (target - from) * (1 - (1 - p) ** 3))
      if (p < 1) frame = requestAnimationFrame(step)
    }
    frame = requestAnimationFrame(step)
    return () => cancelAnimationFrame(frame)
  }, [target])
  return shown
}
