import test from 'node:test'
import assert from 'node:assert/strict'
import { rosterTooltipPosition } from '../src/lib/rosterTooltipPosition.ts'

const viewport = { width: 390, height: 800 }
const tooltip = { width: 256, height: 180 }

test('roster opens below an anchor when there is space', () => {
  assert.deepEqual(rosterTooltipPosition({ left: 40, right: 110, top: 100, bottom: 130 }, tooltip, viewport, 'left'), { left: 40, top: 136, maxHeight: 656 })
})

test('roster flips above near the bottom and clamps at the right edge', () => {
  assert.deepEqual(rosterTooltipPosition({ left: 320, right: 380, top: 710, bottom: 740 }, tooltip, viewport, 'left'), { left: 126, top: 524, maxHeight: 696 })
})

test('roster clamps left and limits height in a short viewport', () => {
  const result = rosterTooltipPosition({ left: 0, right: 20, top: 80, bottom: 110 }, { width: 256, height: 500 }, { width: 390, height: 200 }, 'center')
  assert.deepEqual(result, { left: 8, top: 116, maxHeight: 76 })
})

test('right alignment respects the anchor edge', () => {
  assert.equal(rosterTooltipPosition({ left: 270, right: 350, top: 100, bottom: 130 }, tooltip, viewport, 'right').left, 94)
})
