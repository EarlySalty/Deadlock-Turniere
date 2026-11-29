(() => {
  const out = { width: innerWidth, scroll: document.documentElement.scrollWidth, overflow: [], overridden: [], own: null }
  const vw = innerWidth
  const add = (list, item) => { list[list.length] = item }
  for (const el of document.querySelectorAll('body *')) {
    const r = el.getBoundingClientRect()
    if (!r.width || !r.height) continue
    const cs = getComputedStyle(el)
    if (cs.position === 'fixed' || el.closest('[aria-hidden="true"]')) continue
    const clipped = ['hidden', 'clip', 'auto', 'scroll'].includes(cs.overflowX)
    const text = [...el.childNodes].some(n => n.nodeType === 3 && n.textContent.trim().length > 15)
    if (text && el.scrollWidth > el.clientWidth + 1 && cs.textOverflow !== 'ellipsis' && !['auto', 'scroll'].includes(cs.overflowX)) {
      add(out.overflow, { tag: el.tagName, cls: String(el.className).slice(0, 80), text: el.textContent.trim().slice(0, 50), sw: el.scrollWidth, cw: el.clientWidth })
    }
    if (text && el.scrollHeight > el.clientHeight + 2 && !['auto', 'scroll', 'hidden', 'clip'].includes(cs.overflowY) && cs.display !== 'inline') {
      add(out.overflow, { tag: el.tagName, cls: String(el.className).slice(0, 80), text: el.textContent.trim().slice(0, 50), sh: el.scrollHeight, ch: el.clientHeight, font: cs.fontFamily.slice(0, 40), lh: cs.lineHeight, wrap: cs.textWrap || cs.textWrapStyle })
    }
    if (text && r.right > vw + 1 && !clipped) {
      let p = el.parentElement, inScroller = false
      while (p) { const pc = getComputedStyle(p); if (['auto', 'scroll'].includes(pc.overflowX)) { inScroller = true; break } p = p.parentElement }
      if (!inScroller) add(out.overflow, { tag: el.tagName, cls: String(el.className).slice(0, 80), text: el.textContent.trim().slice(0, 50), right: Math.round(r.right), vw })
    }
  }
  const rules = []
  const others = []
  const walk = (list, layer) => {
    for (const rule of list) {
      const kind = rule.constructor.name
      if (kind === 'CSSLayerBlockRule') walk(rule.cssRules, layer || rule.name)
      else if (kind === 'CSSMediaRule') { if (matchMedia(rule.media.mediaText).matches) walk(rule.cssRules, layer) }
      else if (kind === 'CSSSupportsRule') walk(rule.cssRules, layer)
      else if (rule.selectorText) add(layer === 'components' ? rules : others, { rule, layer: layer || 'unlayered' })
    }
  }
  for (const sheet of document.styleSheets) { try { walk(sheet.cssRules, '') } catch (e) {} }
  const declares = (style, prop) => [...style].some(q => q === prop)
  const winner = (el, prop) => {
    if (declares(el.style, prop)) return 'inline'
    for (const { rule, layer } of others) {
      if (layer === 'base' || layer === 'theme' || layer === 'properties') continue
      let hit = false
      try { hit = el.matches(rule.selectorText) } catch (e) {}
      if (hit && declares(rule.style, prop)) return layer + ' ' + rule.selectorText.slice(0, 50)
    }
    return 'same-layer'
  }
  out.layeredRules = rules.length
  const seen = new Set()
  for (const { rule } of rules) {
    let els
    try { els = document.querySelectorAll(rule.selectorText) } catch (e) { continue }
    for (const el of els) {
      const props = [...rule.style].filter(p => !p.startsWith('--'))
      if (!props.length) continue
      const before = props.map(p => getComputedStyle(el).getPropertyValue(p))
      const saved = el.getAttribute('style')
      for (const p of rule.style) el.style.setProperty(p, rule.style.getPropertyValue(p))
      const after = props.map(p => getComputedStyle(el).getPropertyValue(p))
      if (saved === null) el.removeAttribute('style'); else el.setAttribute('style', saved)
      props.forEach((p, i) => {
        if (before[i] === after[i]) return
        const key = rule.selectorText + '|' + p + '|' + String(el.className).slice(0, 60)
        if (seen.has(key)) return
        seen.add(key)
        add(out.overridden, { sel: rule.selectorText, prop: p, el: el.tagName + '.' + String(el.className).slice(0, 70), have: before[i].slice(0, 40), want: after[i].slice(0, 40), by: winner(el, p) })
      })
    }
  }
  const own = document.querySelector('.dl-roster__team[data-own]')
  if (own) { const c = getComputedStyle(own); out.own = { border: c.borderLeftColor, top: c.borderTopColor, shadow: c.boxShadow.slice(0, 90) } }
  const li = document.querySelector('.dl-roster__team-members li')
  if (li) out.memberLi = { radius: getComputedStyle(li).borderTopLeftRadius, bg: getComputedStyle(li).backgroundColor }
  return out
})()
