import { useMemo, useState } from 'react'
import { Network, X } from 'lucide-react'
import { Button } from '@/components/vedute/button'
import { Alert, AlertDescription, AlertTitle } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Dialog, DialogClose, DialogContent, DialogDescription, DialogHeader, DialogTitle, DialogTrigger } from '@/components/ui/dialog'
import { errorText, useT } from '@/i18n'
import { api } from '@/lib/api'
import { usePollJob } from '@/lib/ai-jobs'
import type { PollSpec } from '@/lib/poll-store'
import { markAiUsageStale } from '@/lib/ai-usage-events'

type NodeKind = 'claim' | 'premise' | 'boundary' | 'rebuttal' | 'precision' | 'independent_judgment' | 'opposing_proposition'
type Relation = 'support' | 'attack' | 'qualify' | 'precision' | 'reflect' | 'context_only'
export type ArgumentNode = {
  id: string
  kind: NodeKind
  label: string
  source_round: number
  evidence: string
  parent: string | null
  relation: Relation | null
  origin: 'user' | 'assistant_question_scenario'
  children: ArgumentNode[]
}
type Transition = { from_root: string; to_root: string; source_round: number; evidence: string; label: string }
type Tree = {
  topic_id: string
  title: string
  node_count: number
  review_status: string
  root: ArgumentNode
  original_root?: ArgumentNode
  transitions?: Transition[]
}
type TreeView = {
  status: 'missing' | 'pending' | 'ready' | 'failed'
  tree: Tree | null
  prompt_version: string | null
  completed_at: string | null
}
type ViewState =
  | { kind: 'loading' | 'pending' | 'failed' | 'slow' }
  | { kind: 'ready'; tree: Tree }
  | { kind: 'error'; error: unknown }

const POLL_MS = 1000
const MAX_POLL_MS = 15 * 60 * 1000

function treeSpec(conversationId: string, postFirst: boolean): PollSpec<TreeView> {
  const path = '/api/conversations/' + conversationId + '/argument-tree'
  let posted = !postFirst
  const post = async (signal: AbortSignal) => {
    try {
      return await api.post<TreeView>(path, undefined, signal)
    } finally {
      markAiUsageStale()
    }
  }
  return {
    fetch: async (signal) => {
      if (!posted) {
        posted = true
        return post(signal)
      }
      const result = await api.get<TreeView>(path, signal)
      return result.status === 'missing' ? post(signal) : result
    },
    next: (r) => (r.status === 'pending' ? 'poll-limited' : 'done'),
    intervalMs: POLL_MS,
    maxMs: MAX_POLL_MS,
  }
}

export function ArgumentTreePanel({ conversationId, topicTitle, showRawData = true }: {
  conversationId: string
  topicTitle: string
  showRawData?: boolean
}) {
  const t = useT()
  const [open, setOpen] = useState(false)
  const [started, setStarted] = useState(false)
  const spec = useMemo(() => treeSpec(conversationId, false), [conversationId])
  const { state: poll, restart } = usePollJob(started ? `argtree:${conversationId}` : null, spec)

  const state: ViewState = poll.error !== undefined ? { kind: 'error', error: poll.error }
    : poll.data?.status === 'ready' && poll.data.tree ? { kind: 'ready', tree: poll.data.tree }
    : poll.data?.status === 'failed' ? { kind: 'failed' }
    : poll.timedOut ? { kind: 'slow' }
    : poll.data ? { kind: 'pending' }
    : { kind: 'loading' }

  const busy = open && (state.kind === 'loading' || state.kind === 'pending')
  return (
    <Dialog open={open} onOpenChange={(next) => {
      if (next && started && !poll.polling) restart({})
      if (next) setStarted(true)
      setOpen(next)
    }}>
      <DialogTrigger asChild>
        <Button variant="quiet" disabled={busy}><Network aria-hidden />{t('chat.tree.button')}</Button>
      </DialogTrigger>
      <DialogContent showCloseButton={false} className="max-h-[90dvh] overflow-y-auto sm:max-w-4xl">
        {/* Vedute 按鈕自己是 relative，絕對定位要放在外層，否則按鈕會被撐成一整行。 */}
        <div className="absolute top-2 right-2">
          <DialogClose asChild>
            <Button variant="icon" aria-label={t('chat.tree.close')}><X aria-hidden /></Button>
          </DialogClose>
        </div>
        <DialogHeader className="pr-11">
          <DialogTitle>{t('chat.tree.title')}</DialogTitle>
          <DialogDescription>{t('chat.tree.note')}</DialogDescription>
        </DialogHeader>
        {state.kind === 'loading' || state.kind === 'pending' ? (
          <p role="status" className="py-6 text-sm text-muted-foreground">{t('chat.tree.pending')}</p>
        ) : null}
        {state.kind === 'failed' || state.kind === 'error' ? (
          <Alert variant="destructive" role="alert">
            <AlertTitle>{t('chat.tree.failed')}</AlertTitle>
            {state.kind === 'error' ? <AlertDescription>{errorText(t, state.error)}</AlertDescription> : null}
            <Button variant="quiet" className="mt-3" onClick={() => restart({ spec: treeSpec(conversationId, true) })}>
              {t('chat.tree.retry')}
            </Button>
          </Alert>
        ) : null}
        {state.kind === 'slow' ? (
          <Alert role="status">
            <AlertTitle>{t('chat.tree.slow')}</AlertTitle>
            <Button variant="quiet" className="mt-3" onClick={() => restart({})}>
              {t('chat.tree.check')}
            </Button>
          </Alert>
        ) : null}
        {state.kind === 'ready' ? (
          <div className="min-w-0 space-y-4">
            <p className="text-sm font-medium">{topicTitle} · {t('chat.tree.count', { count: state.tree.node_count })}</p>
            {state.tree.original_root && state.tree.transitions?.[0] ? (
              <div className="min-w-0 space-y-2">
                <p className="text-xs text-muted-foreground lg:hidden">{t('chat.tree.scroll')}</p>
                <div role="group" tabIndex={0} className="min-w-0 overflow-x-auto" aria-label={t('chat.tree.title')}>
                  <div className="flex w-max min-w-full items-start gap-4">
                    <section className="w-64 shrink-0 sm:w-80" aria-label={t('chat.tree.original')}>
                      <h3 className="mb-2 text-sm font-medium">{t('chat.tree.original')}</h3>
                      <ul><TreeNode node={state.tree.original_root} root /></ul>
                    </section>
                    <div className="mt-7 w-48 shrink-0 text-center break-words">
                      <details data-testid="argument-tree-transition" className="rounded-lg border bg-card p-3">
                        <summary className="cursor-pointer text-sm font-medium">
                          <span aria-hidden="true">→</span> {state.tree.transitions[0].label}
                        </summary>
                        <p className="mt-2 text-xs text-muted-foreground">{t('chat.tree.round', { count: state.tree.transitions[0].source_round })}</p>
                        <blockquote className="mt-1 border-l-2 pl-3 text-sm whitespace-pre-wrap break-words">{state.tree.transitions[0].evidence}</blockquote>
                      </details>
                    </div>
                    <section className="w-64 shrink-0 sm:w-80" aria-label={t('chat.tree.current')}>
                      <h3 className="mb-2 text-sm font-medium">{t('chat.tree.current')}</h3>
                      <ul><TreeNode node={state.tree.root} root /></ul>
                    </section>
                  </div>
                </div>
              </div>
            ) : <ul className="min-w-0" aria-label={t('chat.tree.title')}><TreeNode node={state.tree.root} root /></ul>}
            {showRawData && <details className="rounded-lg border p-3">
              <summary className="cursor-pointer text-sm font-medium">{t('chat.tree.json')}</summary>
              <pre data-testid="argument-tree-json" className="mt-3 max-h-96 overflow-auto text-xs whitespace-pre-wrap break-all">
                {JSON.stringify(state.tree, null, 2)}
              </pre>
            </details>}
          </div>
        ) : null}
      </DialogContent>
    </Dialog>
  )
}

function TreeNode({ node, root = false }: { node: ArgumentNode; root?: boolean }) {
  const t = useT()
  const kindKey = ('chat.tree.kind.' + node.kind) as import('@/i18n').MessageKey
  const relationKey = ('chat.tree.relation.' + node.relation) as import('@/i18n').MessageKey
  return (
    <li className="relative min-w-0">
      {!root ? (
        <svg aria-hidden="true" className="absolute -left-5 top-0 text-border" width="20" height="26" fill="none">
          <path d="M1 0V18H18" stroke="currentColor" strokeWidth="2" />
        </svg>
      ) : null}
      <details open className="mb-3 rounded-lg border bg-card px-3 open:pb-3">
        <summary className="min-h-11 cursor-pointer py-3 break-words text-sm font-medium">
          <span>{node.label}</span>
          <span className="ml-2 inline-flex flex-wrap gap-1 align-middle">
            <Badge variant={root ? 'default' : 'secondary'}>{t(kindKey)}</Badge>
            {node.relation ? <Badge variant="outline">{t(relationKey)}</Badge> : null}
          </span>
        </summary>
        <p className="text-xs text-muted-foreground">{t('chat.tree.round', { count: node.source_round })}</p>
        <blockquote className="mt-1 border-l-2 pl-3 text-sm whitespace-pre-wrap break-words">{node.evidence}</blockquote>
        {node.children.length > 0 ? (
          <ul className="mt-3 ml-2 border-l pl-5">{node.children.map((child) => <TreeNode key={child.id} node={child} />)}</ul>
        ) : null}
      </details>
    </li>
  )
}
