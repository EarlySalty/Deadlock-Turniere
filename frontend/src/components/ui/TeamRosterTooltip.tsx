import { useState, useRef, useId, useEffect, useLayoutEffect, type ReactNode } from 'react'
import { createPortal } from 'react-dom'
import { rosterTooltipPosition } from '@/lib/rosterTooltipPosition'
import { Crown, User } from 'lucide-react'
import type { TeamMemberPublic } from '@/types/tournament'
import { playerName } from '@/lib/playerName'

interface TeamRosterTooltipProps {
  children: ReactNode
  teamName: string
  members: TeamMemberPublic[]
  align?: 'left' | 'center' | 'right'
  disabled?: boolean
  block?: boolean
}

function avgRankScore(members: TeamMemberPublic[]): number {
  if (members.length === 0) return 0
  const sum = members.reduce((total, member) => total + (member.rank_score ?? 0), 0)
  return Math.round((sum / members.length) * 10) / 10
}

export default function TeamRosterTooltip({
  children,
  teamName,
  members,
  align = 'center',
  disabled = false,
  block = false,
}: TeamRosterTooltipProps) {
  const [open, setOpen] = useState(false)
  const tooltipId = useId()
  const closeTimer = useRef<number | null>(null)
  const anchorRef = useRef<HTMLElement>(null)
  const tooltipRef = useRef<HTMLDivElement>(null)
  const visible = open && !disabled && members.length > 0

  useEffect(() => () => {
    if (closeTimer.current !== null) window.clearTimeout(closeTimer.current)
  }, [])

  useLayoutEffect(() => {
    if (!visible) return
    const anchor = anchorRef.current
    const tooltip = tooltipRef.current
    if (!anchor || !tooltip) return

    const position = () => {
      const rect = anchor.getBoundingClientRect()
      const viewport = { width: document.documentElement.clientWidth, height: document.documentElement.clientHeight }
      let left = Math.max(0, rect.left)
      let right = Math.min(viewport.width, rect.right)
      let top = Math.max(0, rect.top)
      let bottom = Math.min(viewport.height, rect.bottom)
      for (let parent = anchor.parentElement; parent && parent !== document.body; parent = parent.parentElement) {
        const style = getComputedStyle(parent)
        if (style.overflowX !== 'visible' || style.overflowY !== 'visible') {
          const bounds = parent.getBoundingClientRect()
          if (style.overflowX !== 'visible') {
            left = Math.max(left, bounds.left)
            right = Math.min(right, bounds.right)
          }
          if (style.overflowY !== 'visible') {
            top = Math.max(top, bounds.top)
            bottom = Math.min(bottom, bounds.bottom)
          }
        }
      }
      if (right <= left || bottom <= top) {
        tooltip.style.visibility = 'hidden'
        return
      }
      const size = tooltip.getBoundingClientRect()
      const naturalHeight = tooltip.scrollHeight + (tooltip.offsetHeight - tooltip.clientHeight)
      if (size.width <= 0 || naturalHeight <= 0) return
      const placement = rosterTooltipPosition({ left, right, top, bottom }, { width: size.width, height: naturalHeight }, viewport, align)
      tooltip.style.left = String(placement.left) + "px"
      tooltip.style.top = String(placement.top) + "px"
      tooltip.style.maxHeight = String(placement.maxHeight) + "px"
      tooltip.style.visibility = 'visible'
    }

    position()
    const frame = window.requestAnimationFrame(position)
    const observer = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(position)
    observer?.observe(anchor)
    observer?.observe(tooltip)
    window.addEventListener('resize', position)
    window.addEventListener('scroll', position, true)
    window.visualViewport?.addEventListener('resize', position)
    const escape = (event: KeyboardEvent) => {
      if (event.key === 'Escape') setOpen(false)
    }
    window.addEventListener('keydown', escape)
    return () => {
      window.cancelAnimationFrame(frame)
      observer?.disconnect()
      window.removeEventListener('resize', position)
      window.removeEventListener('scroll', position, true)
      window.visualViewport?.removeEventListener('resize', position)
      window.removeEventListener('keydown', escape)
    }
  }, [visible, align, members])

  if (disabled || members.length === 0) {
    return <>{children}</>
  }

  const captain = members.find((member) => member.role === 'captain') ?? null
  const others = members.filter((member) => member.role !== 'captain')
  const avg = avgRankScore(members)

  const show = () => {
    if (closeTimer.current !== null) {
      window.clearTimeout(closeTimer.current)
      closeTimer.current = null
    }
    setOpen(true)
  }

  const hide = () => {
    if (closeTimer.current !== null) window.clearTimeout(closeTimer.current)
    closeTimer.current = window.setTimeout(() => {
      closeTimer.current = null
      setOpen(false)
    }, 120)
  }

  const Trigger = block ? 'div' : 'span'

  return (
    <>
      <Trigger
        ref={(element) => { anchorRef.current = element }}
        className={`min-w-0 max-w-full cursor-help rounded-sm focus-visible:outline-2 focus-visible:outline-primary ${block ? 'block' : 'inline-block'}`}
        tabIndex={0}
        data-roster-trigger
        onMouseEnter={show}
        onMouseLeave={hide}
        onFocus={show}
        onBlur={hide}
        aria-describedby={visible ? tooltipId : undefined}
      >
        {children}
      </Trigger>

      {visible && createPortal(
        <div
          ref={tooltipRef}
          id={tooltipId}
          role="tooltip"
          onMouseEnter={show}
          onMouseLeave={hide}
          className="fixed invisible z-[60] w-64 max-w-[calc(100vw-16px)] overflow-y-auto rounded-lg border border-border bg-[var(--color-panel-solid)] p-3 shadow-xl shadow-black/40 text-xs text-foreground"
        >
          <div className="flex items-center justify-between gap-2 border-b border-border/60 pb-2">
            <span className="min-w-0 truncate font-semibold text-foreground" title={teamName}>{teamName}</span>
            <span className="text-xs text-muted">Ø {avg}</span>
          </div>

          <ul className="mt-2 space-y-1">
            {captain && (
              <li className="flex items-center gap-2">
                <Crown size={12} className="text-amber-400 shrink-0" />
                <span className="min-w-0 truncate font-medium text-foreground" title={playerName(captain.discord_name)}>
                  {playerName(captain.discord_name)}
                </span>
                {captain.rank && (
                  <span className="ml-auto text-xs uppercase tracking-wide text-muted">
                    {captain.rank}
                  </span>
                )}
              </li>
            )}

            {others.map((member, index) => (
              <li
                key={member.id ?? `${member.discord_name}-${index}`}
                className="flex items-center gap-2"
              >
                <User size={12} className="text-muted shrink-0" />
                <span className="min-w-0 truncate text-foreground/90" title={playerName(member.discord_name)}>
                  {playerName(member.discord_name)}
                </span>
                {member.rank && (
                  <span className="ml-auto text-xs uppercase tracking-wide text-muted">
                    {member.rank}
                  </span>
                )}
              </li>
            ))}
          </ul>
        </div>,
        document.body,
      )}
    </>
  )
}
