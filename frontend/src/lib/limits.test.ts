import { expect, test } from 'vitest'
import openapi from '../../../docs/api/openapi.json' with { type: 'json' }
import { charCount, LIMITS, overLimit, translationLimit } from './limits'

type Schema = { properties: Record<string, { maxLength?: number; maximum?: number }> }
const schemas = openapi.components.schemas as unknown as Record<string, Schema>
const property = (schema: string, name: string) => schemas[schema]?.properties[name]

test.each([
  ['MePatch', 'display_name', LIMITS.personName],
  ['NewTopic', 'title', LIMITS.title],
  ['TopicPatch', 'title', LIMITS.title],
  ['NewActivity', 'title', LIMITS.title],
  ['NewActivity', 'description', LIMITS.description],
  ['ActivityPatch', 'title', LIMITS.title],
  ['ActivityPatch', 'description', LIMITS.description],
  ['NewClassroom', 'name', LIMITS.title],
  ['NewClassroom', 'year_label', LIMITS.yearLabel],
  ['NewClassroom', 'description', LIMITS.description],
  ['ClassroomPatch', 'name', LIMITS.title],
  ['ClassroomPatch', 'year_label', LIMITS.yearLabel],
  ['NewAnnouncement', 'text_zh_tw', LIMITS.announcement],
  ['AnnouncementPatch', 'text_zh_tw', LIMITS.announcement],
  ['EmailBody', 'email', LIMITS.email],
])('%s.%s 的字數上限與後端相同', (schema, name, limit) => {
  expect(property(schema, name)?.maxLength).toBe(limit)
})

test.each([
  ['TaskUpdate', 'goal', LIMITS.taskGoal],
  ['TaskUpdate', 'reward', LIMITS.taskReward],
  ['PartUpdate', 'price', LIMITS.partPrice],
])('%s.%s 的數值上限與後端相同', (schema, name, limit) => {
  expect(property(schema, name)?.maximum).toBe(limit)
})

test('字數以 Unicode 字元計，去頭尾空白後再算', () => {
  expect(charCount(' 😀字 ')).toBe(2)
  expect(overLimit(` ${'😀'.repeat(100)} `, 100)).toBe(false)
  expect(overLimit('字'.repeat(101), 100)).toBe(true)
})

test('沒改動的舊內容不算超過', () => {
  const old = '舊'.repeat(150)
  expect(overLimit(old, 100, old)).toBe(false)
  expect(overLimit(`${old}改`, 100, old)).toBe(true)
})

test('譯文上限是原文上限的 2 倍，舊的長原文以實際長度計', () => {
  expect(translationLimit('title', '題目')).toBe(200)
  expect(translationLimit('q:為什麼？', '為什麼？')).toBe(400)
  expect(translationLimit('title', '題'.repeat(150))).toBe(300)
})
