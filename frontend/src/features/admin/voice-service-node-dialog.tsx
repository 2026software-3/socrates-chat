import { useState, type FormEvent } from 'react'
import { Alert, AlertTitle } from '@/components/ui/alert'
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Button } from '@/components/vedute/button'
import type {
  NodeStatus,
  VoiceServiceKind,
  VoiceServiceNodeRow,
} from '@/features/admin/service-health-model'
import { errorText, useT, type MessageKey } from '@/i18n'
import { api } from '@/lib/api'

export type NodeDialogTarget = { mode: 'create' } | { mode: 'edit'; node: VoiceServiceNodeRow }

const KINDS: VoiceServiceKind[] = ['asr', 'tts', 'session']
const KIND_LABEL: Record<VoiceServiceKind, MessageKey> = {
  asr: 'admin.services.nodes.kind.asr',
  tts: 'admin.services.nodes.kind.tts',
  session: 'admin.services.nodes.kind.session',
}
const STATUSES: NodeStatus[] = ['active', 'draining', 'disabled']
const STATUS_LABEL: Record<NodeStatus, MessageKey> = {
  active: 'admin.services.voiceNodes.status.active',
  draining: 'admin.services.voiceNodes.status.draining',
  disabled: 'admin.services.voiceNodes.status.disabled',
}

/** 新增或編輯一個語音服務節點；成功後呼叫 `onSaved`，由父層重新讀取清單。 */
export function VoiceServiceNodeDialog({
  target,
  onClose,
  onSaved,
}: {
  target: NodeDialogTarget | undefined
  onClose: () => void
  onSaved: () => void
}) {
  return (
    <Dialog open={target !== undefined} onOpenChange={(open) => !open && onClose()}>
      <DialogContent showCloseButton={false}>
        {/* key：換一個目標就重設表單，不會殘留上一個節點的輸入 */}
        {target ? (
          <NodeForm key={target.mode === 'edit' ? target.node.id : 'create'} target={target} onClose={onClose} onSaved={onSaved} />
        ) : null}
      </DialogContent>
    </Dialog>
  )
}

function NodeForm({
  target,
  onClose,
  onSaved,
}: {
  target: NodeDialogTarget
  onClose: () => void
  onSaved: () => void
}) {
  const t = useT()
  const editing = target.mode === 'edit' ? target.node : undefined
  const [name, setName] = useState(editing?.label && typeof editing.label === 'string' ? editing.label : '')
  const [kind, setKind] = useState<VoiceServiceKind>(editing?.kind ?? 'tts')
  const [url, setUrl] = useState(editing?.url ?? '')
  const [status, setStatus] = useState<NodeStatus>(editing?.node_status ?? 'active')
  const [token, setToken] = useState('')
  const [clearToken, setClearToken] = useState(false)
  const [pending, setPending] = useState(false)
  const [error, setError] = useState<unknown>()
  const nodeKind = editing?.kind ?? kind

  async function submit(e: FormEvent) {
    e.preventDefault()
    if (pending) return
    setPending(true)
    setError(undefined)
    // 密鑰只在有輸入或要清除時才送；留空且沒有清除就不動既有的密鑰
    const newToken = token.trim()
    try {
      if (editing) {
        const body: Record<string, string> = { name, url, status }
        if (clearToken) body.token = ''
        else if (newToken) body.token = newToken
        await api.patch(`/api/admin/voice-service-nodes/${editing.id}`, body)
      } else {
        const body: Record<string, string> = { name, kind, url }
        if (kind === 'session' && newToken) body.token = newToken
        await api.post('/api/admin/voice-service-nodes', body)
      }
      onSaved()
      onClose()
    } catch (err) {
      setError(err)
    } finally {
      setPending(false)
    }
  }

  return (
    <>
      <DialogHeader>
        <DialogTitle>{t(editing ? 'admin.services.nodes.editTitle' : 'admin.services.nodes.addTitle')}</DialogTitle>
        <DialogDescription>{t(editing ? 'admin.services.nodes.editDesc' : 'admin.services.nodes.addDesc')}</DialogDescription>
      </DialogHeader>
      <form onSubmit={submit} className="space-y-4" noValidate>
        <div className="space-y-1.5">
          <Label htmlFor="node-name">{t('admin.services.nodes.name')}</Label>
          <Input
            id="node-name"
            value={name}
            required
            maxLength={100}
            onChange={(e) => setName(e.target.value)}
          />
        </div>

        {editing ? null : (
          <div role="group" aria-label={t('admin.services.nodes.kindGroup')} className="space-y-1.5">
            <p className="type-body-strong text-ink">{t('admin.services.nodes.kind')}</p>
            <div className="flex flex-wrap gap-2">
              {KINDS.map((k) => (
                <Button
                  key={k}
                  type="button"
                  variant={k === kind ? 'primary' : 'quiet'}
                  aria-pressed={k === kind}
                  onClick={() => setKind(k)}
                >
                  {t(KIND_LABEL[k])}
                </Button>
              ))}
            </div>
          </div>
        )}

        <div className="space-y-1.5">
          <Label htmlFor="node-url">{t('admin.services.nodes.url')}</Label>
          <Input
            id="node-url"
            value={url}
            required
            inputMode="url"
            autoComplete="off"
            spellCheck={false}
            aria-describedby="node-url-hint"
            onChange={(e) => setUrl(e.target.value)}
          />
          <p id="node-url-hint" className="type-note text-ink-soft">
            {t(nodeKind === 'session' ? 'admin.services.nodes.urlHintSession' : 'admin.services.nodes.urlHint')}
          </p>
        </div>

        {nodeKind === 'session' ? (
          <div className="space-y-1.5">
            <Label htmlFor="node-token">{t('admin.services.nodes.tokenLabel')}</Label>
            <Input
              id="node-token"
              type="password"
              value={token}
              autoComplete="new-password"
              spellCheck={false}
              aria-describedby="node-token-hint"
              disabled={clearToken}
              onChange={(e) => setToken(e.target.value)}
            />
            <p id="node-token-hint" className="type-note text-ink-soft">
              {t(
                clearToken
                  ? 'admin.services.nodes.tokenHintClear'
                  : editing?.token_set
                    ? 'admin.services.nodes.tokenHintSet'
                    : 'admin.services.nodes.tokenHint',
              )}
            </p>
            {editing?.token_set ? (
              <Button
                type="button"
                variant={clearToken ? 'primary' : 'quiet'}
                aria-pressed={clearToken}
                onClick={() => {
                  setClearToken((on) => !on)
                  setToken('')
                }}
              >
                {t('admin.services.nodes.clearToken')}
              </Button>
            ) : null}
          </div>
        ) : null}

        {editing ? (
          <div role="group" aria-label={t('admin.services.nodes.statusGroup')} className="space-y-1.5">
            <p className="type-body-strong text-ink">{t('admin.services.nodes.status')}</p>
            <div className="flex flex-wrap gap-2">
              {STATUSES.map((s) => (
                <Button
                  key={s}
                  type="button"
                  variant={s === status ? 'primary' : 'quiet'}
                  aria-pressed={s === status}
                  onClick={() => setStatus(s)}
                >
                  {t(STATUS_LABEL[s])}
                </Button>
              ))}
            </div>
          </div>
        ) : null}

        {error ? (
          <Alert variant="destructive" role="alert">
            <AlertTitle>{errorText(t, error)}</AlertTitle>
          </Alert>
        ) : null}

        <div className="flex justify-end gap-2">
          <Button type="button" variant="quiet" disabled={pending} onClick={onClose}>
            {t('common.cancel')}
          </Button>
          <Button type="submit" variant="primary" disabled={pending || !name.trim() || !url.trim()}>
            {pending
              ? t(editing ? 'admin.services.nodes.saving' : 'admin.services.nodes.creating')
              : t(editing ? 'common.save' : 'admin.services.nodes.create')}
          </Button>
        </div>
      </form>
    </>
  )
}
