import { useContext, type MouseEvent } from 'react'
import { Link, useLocation, useNavigate, useParams } from 'react-router'
import { Button } from '@/components/vedute/button'
import type { Thought } from '@/features/chat/argument-tree-thought'
import { TeacherTreeContext, TreePlaceContext } from '@/features/chat/tree-place'
import { useT } from '@/i18n'
import { roundHash } from '@/lib/round-hash'

/** 從原句回到對話的那一回合。 */
export function RoundLink({ thought }: { thought: Thought }) {
  const t = useT()
  const { id = '' } = useParams()
  const here = useLocation()
  const navigate = useNavigate()
  const placeOf = useContext(TreePlaceContext)
  if (useContext(TeacherTreeContext)) return null
  const to = `/conversations/${id}${roundHash(thought.round)}`

  async function leave(event: MouseEvent) {
    // 開新分頁等操作交給瀏覽器
    if (event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return
    event.preventDefault()
    const state = { treePlace: placeOf(thought.key) }
    // 先記在這一頁的歷史紀錄，按瀏覽器的上一頁也能回到同一個想法
    await navigate(`${here.pathname}${here.search}${here.hash}`, { replace: true, state })
    await navigate(to, { state })
  }
  return (
    <Button asChild variant="link" className="self-start whitespace-normal text-start">
      <Link to={to} onClick={(event) => void leave(event)}>{t('chat.tree.toRound', { count: thought.round })}</Link>
    </Button>
  )
}
