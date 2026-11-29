type Rect = { left: number; right: number; top: number; bottom: number }
type Size = { width: number; height: number }
type Alignment = 'left' | 'center' | 'right'

export function rosterTooltipPosition(anchor: Rect, tooltip: Size, viewport: Size, align: Alignment) {
  const margin = 8
  const gap = 6
  const below = Math.max(0, viewport.height - margin - anchor.bottom - gap)
  const above = Math.max(0, anchor.top - gap - margin)
  const flip = tooltip.height > below && above > below
  const maxHeight = flip ? above : below
  const height = Math.min(tooltip.height, maxHeight)
  const desiredLeft = align === 'left' ? anchor.left
    : align === 'right' ? anchor.right - tooltip.width
      : (anchor.left + anchor.right - tooltip.width) / 2
  const left = Math.max(margin, Math.min(desiredLeft, viewport.width - margin - tooltip.width))
  const top = Math.max(margin, flip ? anchor.top - gap - height : anchor.bottom + gap)
  return { left, top, maxHeight }
}
