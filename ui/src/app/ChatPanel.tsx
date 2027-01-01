import { useEffect, useRef, useState, type FormEvent, type KeyboardEvent } from 'react'
import type { Api } from '../contracts'
import { count } from '../format'
import { PanelHeader, useLoad } from '../panels/shared'
import { Markdown } from './Markdown'
import type { Chat } from './useChat'

const SUGGESTIONS = ['What is taking up the most space?', 'What can I safely delete?', 'What grew lately?']

export interface ChatPanelProps {
  api: Api
  chat: Chat
  /** Items Claude has put in the cart during this conversation. */
  added: number
  onOpenCart: () => void
  onConnect: () => void
  onClose: () => void
}

export function ChatPanel({ api, chat, added, onOpenCart, onConnect, onClose }: ChatPanelProps) {
  const [text, setText] = useState('')
  const apps = useLoad(() => api.claudeApps(), [api])
  const scroller = useRef<HTMLDivElement>(null)
  const scrolled = useRef({ question: 0, top: 0, max: 0, follow: false })
  const { messages, busy, doing, error } = chat
  const missing = apps.data?.code.found === false

  // Keeps the question in sight above its answer. Someone who scrolls to the end is followed there.
  useEffect(() => {
    const el = scroller.current
    const questions = el?.querySelectorAll('.said-you')
    const question = questions?.[questions.length - 1]
    if (!el || !question) return
    const state = scrolled.current
    const max = Math.max(0, el.scrollHeight - el.clientHeight)
    if (state.question !== questions.length) Object.assign(state, { question: questions.length, follow: false })
    else if (el.scrollTop < state.top - 2) state.follow = false
    else if (el.scrollTop > state.top + 2 && el.scrollTop >= state.max - 4) state.follow = true
    const moved = !state.follow && Math.abs(el.scrollTop - state.top) > 2 && state.top > 0
    if (!moved) {
      const start = question.getBoundingClientRect().top - el.getBoundingClientRect().top + el.scrollTop
      state.top = state.follow ? max : Math.min(max, Math.max(0, start))
      el.scrollTop = state.top
    }
    state.max = max
  }, [messages, doing, error])

  const submit = (e?: FormEvent) => {
    e?.preventDefault()
    if (chat.send(text)) setText('')
  }

  const keyDown = (e: KeyboardEvent) => {
    if (e.key !== 'Enter' || e.shiftKey || e.nativeEvent.isComposing) return
    e.preventDefault()
    submit()
  }

  return (
    <section className="panel chat" aria-label="Chat with Claude">
      <PanelHeader title="Ask Claude" back={{ label: 'Back to findings', onClick: onClose }} />
      <div className="chat-scroll" ref={scroller}>
        {missing ? (
          <div className="chat-intro">
            <p>The chat needs Claude Code, which was not found on this computer.</p>
            <button type="button" className="filled" onClick={onConnect}>Open connections</button>
          </div>
        ) : messages.length === 0 && (
          <div className="chat-intro">
            <p>Claude can look through your scan, explain what is using space, and put things in your cart for you to approve.</p>
            <p className="muted">Names of the files it looks at go to Claude. Folders hidden from Claude stay hidden.</p>
            {SUGGESTIONS.map((s) => <button key={s} type="button" className="suggestion" onClick={() => chat.send(s)}>{s}</button>)}
          </div>
        )}
        <div role="log" aria-label="Conversation" className="chat-log">
          {messages.map((m, i) => (
            <div key={i} className={`bubble said-${m.from}`}>
              <span className="visually-hidden">{m.from === 'you' ? 'You: ' : 'Claude: '}</span>
              {m.from === 'you' ? <p>{m.text}</p> : <Markdown text={m.text} />}
            </div>
          ))}
        </div>
        {busy && <p role="status" className="chat-doing">{doing ? `${doing}…` : 'Thinking…'}</p>}
        {added > 0 && <button type="button" className="primary" onClick={onOpenCart}>{`Review ${count(added, 'item')}`}</button>}
        {error && (
          <div role="alert" className="chat-error">
            <p className="alert">{error}</p>
            <button type="button" onClick={chat.retry}>Try again</button>
          </div>
        )}
      </div>
      {!missing && (
        <form className="chat-form" onSubmit={submit}>
          <textarea aria-label="Ask Claude" rows={2} placeholder="Ask about your disk" value={text} onChange={(e) => setText(e.target.value)} onKeyDown={keyDown} />
          <div className="chat-actions">
            {(messages.length > 0 || error !== null) && <button type="button" onClick={chat.reset}>New chat</button>}
            {busy
              ? <button type="button" className="filled" onClick={chat.stop}>Stop</button>
              : <button type="submit" className="filled" disabled={!text.trim()}>Send</button>}
          </div>
        </form>
      )}
    </section>
  )
}
