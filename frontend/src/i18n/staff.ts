import { adminMessages } from '@/features/admin/messages'
import { bookMessages } from '@/features/books/messages'
import { classroomsMessages } from '@/features/classrooms/messages'
import { keysMessages } from '@/features/keys/messages'
import { teacherMessages } from '@/features/teacher/messages'
import { registerMessages } from '@/i18n'

/** 只有教職員頁面用到的字串，隨 staff-pages 一起載入，學生不必下載。 */
export const staffBundles = [adminMessages, bookMessages, classroomsMessages, keysMessages, teacherMessages] as const

registerMessages(staffBundles)
