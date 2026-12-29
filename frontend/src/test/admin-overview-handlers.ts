import { http, HttpResponse } from 'msw'

/** `masked`：後端遮蔽參與人數（預設回應）；`participation`：後端不遮蔽時的參與概況；`error`：總覽的統計數字讀取失敗。 */
const scenario = () => sessionStorage.getItem('e2e-admin-overview')
const topic = (id: string, title: string, students: number) => ({
  topic_id: id, title, completed: students, students_participating: students, students_without_position: 0, claims: [], ungrouped: 0,
})

export const adminOverviewHandlers = [
  http.get('/api/activities', () => {
    if (scenario()) return HttpResponse.json({ items: [], next_cursor: null })
  }),
  http.get('/api/dashboard/class', () => {
    if (scenario() !== 'participation') return
    return HttpResponse.json({
      masked: false, students_total: 30, students_participating: 12, completed: 18,
      activities: [{
        activity_id: '00000000-0000-4000-8000-0000000000a1', title: '第一週討論', completed: 18,
        topics: [
          topic('00000000-0000-4000-8000-0000000000b1', '電車難題', 12),
          topic('00000000-0000-4000-8000-0000000000b2', '說謊有沒有可能是對的？如果說實話會傷害你最在乎的人', 6),
        ],
      }],
    })
  }),
  http.get('/api/book-works', () => {
    if (scenario() === 'error') return HttpResponse.json({ error: { code: 'internal', request_id: 'overview' } }, { status: 500 })
  }),
]
