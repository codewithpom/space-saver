import { isTauri } from '@tauri-apps/api/core'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { useEffect, useLayoutEffect, useState } from 'react'
import type { Api } from '../contracts'
import { LOOK_NAMES, lookOf, lookVars, type LookId } from './looks'

export type ThemeChoice = 'system' | 'light' | 'dark'
export type Background = 'both' | 'color' | 'desktop'
export interface Appearance { look: LookId; custom: string; theme: ThemeChoice; background: Background }

const KEY = 'space-saver.appearance'
const DEFAULTS: Appearance = { look: 'sunset', custom: '#e8618c', theme: 'system', background: 'both' }

export function loadAppearance(): Appearance {
  try {
    const stored = (JSON.parse(localStorage.getItem(KEY) ?? 'null') ?? {}) as Partial<Appearance>
    return {
      look: stored.look !== undefined && Object.hasOwn(LOOK_NAMES, stored.look) ? stored.look : DEFAULTS.look,
      custom: typeof stored.custom === 'string' && /^#[0-9a-f]{6}$/i.test(stored.custom) ? stored.custom : DEFAULTS.custom,
      theme: stored.theme === 'light' || stored.theme === 'dark' ? stored.theme : 'system',
      background: stored.background === 'color' || stored.background === 'desktop' ? stored.background : 'both',
    }
  } catch {
    return DEFAULTS
  }
}

export function applyAppearance({ look, custom, background }: Appearance) {
  const root = document.documentElement
  root.dataset.look = look
  root.dataset.background = background
  for (const [name, value] of Object.entries(lookVars(lookOf(look, custom)))) root.style.setProperty(name, value)
}

const report = (e: unknown) => console.error('The look could not be applied to the window', e)

export function useAppearance(api: Api) {
  const [appearance, setAppearance] = useState(loadAppearance)
  const { theme, background } = appearance

  useLayoutEffect(() => {
    applyAppearance(appearance)
    try {
      localStorage.setItem(KEY, JSON.stringify(appearance))
    } catch (e) {
      report(e)
    }
  }, [appearance])

  useEffect(() => {
    if (isTauri()) getCurrentWindow().setTheme(theme === 'system' ? null : theme).catch(report)
  }, [theme])

  const seeThrough = background !== 'color'
  useEffect(() => {
    api.setSeeThrough(seeThrough).catch(report)
  }, [api, seeThrough])

  useEffect(() => {
    const root = document.documentElement
    const off = api.onEvent((event) => {
      if (event.type === 'window_moving') root.classList.toggle('moving', event.moving)
    })
    return () => {
      off()
      root.classList.remove('moving')
    }
  }, [api])

  return [appearance, setAppearance] as const
}
