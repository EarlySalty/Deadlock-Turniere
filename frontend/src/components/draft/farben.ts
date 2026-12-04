export const GOLD = '#c8a86b'
export const BLAU = '#7caec2'
export const ROT = '#c85e4d'
export const BEREIT_GRUEN = '#70b69c'
export const TINTE = '#0b0b0b'
export const NEUTRAL = '#ffffff'

export function mitAlpha(farbe: string, alpha: number): string {
  const wert = Number.parseInt(farbe.slice(1), 16)
  return `rgba(${(wert >> 16) & 255},${(wert >> 8) & 255},${wert & 255},${alpha})`
}

export function teamFarbe(team: 1 | 2): string {
  return team === 1 ? GOLD : BLAU
}
