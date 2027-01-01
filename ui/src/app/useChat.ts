import { useCallback, useEffect, useRef, useState } from 'react'
import type { Api } from '../contracts'
import { messageOf } from '../panels/shared'

export interface Message { from: 'you' | 'claude'; text: string }

const TOOLS: Record<string, string> = {
  disk_overview: 'Looking at your drives',
  top_items: 'Checking the biggest folders',
  search: 'Searching',
  explain_path: 'Working out what a folder is',
  find_junk: 'Looking for things to clean',
  what_grew: 'Checking what grew',
  propose_cleanup: 'Putting it in your cart',
  clean_safe: 'Cleaning safe caches',
  cleanup_status: 'Checking on the cleanup',
}

/** The conversation. It lives in the app, so it goes on while another panel is shown. */
export function useChat(api: Api) {
  const [messages, setMessages] = useState<Message[]>([])
  const [busy, setBusy] = useState(false)
  const [doing, setDoing] = useState<string | null>(null)
  const [error, setError] = useState<string | null>(null)
  // A ref as well, so that two key presses in one frame cannot ask twice.
  const asking = useRef(false)
  const conversation = useRef(0)
  const last = useRef('')

  useEffect(() => api.onEvent((event) => {
    if (!asking.current) return
    if (event.type === 'chat_tool') setDoing(TOOLS[event.name.replace(/^mcp__.+?__/, '')] ?? 'Working')
    else if (event.type === 'chat_text') {
      setDoing(null)
      setMessages((all) => {
        const tail = all[all.length - 1]
        return tail?.from === 'claude'
          ? [...all.slice(0, -1), { from: 'claude', text: tail.text + event.text }]
          : [...all, { from: 'claude', text: event.text }]
      })
    }
  }), [api])

  const ask = useCallback(async (text: string) => {
    const id = conversation.current
    asking.current = true
    last.current = text
    setBusy(true)
    setError(null)
    try {
      await api.chatSend(text)
    } catch (e) {
      if (id === conversation.current) setError(messageOf(e))
    }
    if (id !== conversation.current) return
    asking.current = false
    setBusy(false)
    setDoing(null)
  }, [api])

  /** False when a question is already being answered. */
  const send = useCallback((text: string) => {
    const question = text.trim()
    if (!question || asking.current) return false
    setMessages((all) => [...all, { from: 'you', text: question }])
    void ask(question)
    return true
  }, [ask])

  const retry = () => { if (!asking.current) void ask(last.current) }
  const stop = () => { api.chatStop().catch((e: unknown) => setError(messageOf(e))) }
  const reset = () => {
    conversation.current++
    asking.current = false
    setMessages([])
    setBusy(false)
    setDoing(null)
    setError(null)
    api.chatReset().catch((e: unknown) => setError(messageOf(e)))
  }

  return { messages, busy, doing, error, send, retry, stop, reset }
}

export type Chat = ReturnType<typeof useChat>
