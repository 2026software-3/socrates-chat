import { useEffect, useState } from 'react'
import { Archive, Pencil, Search } from 'lucide-react'
import { Button } from '@/components/vedute/button'
import { Companion } from '@/components/vedute/companion/companion'
import { ConfirmDialog, ConfirmFact } from '@/components/vedute/confirm-dialog'
import { DialogueBubble, DialogueInput } from '@/components/vedute/dialogue'
import { InfoHint } from '@/components/vedute/info-hint'
import { MoreMenu } from '@/components/vedute/more-menu'
import { IconPopover } from '@/components/vedute/popover'
import { SkeletonRegion } from '@/components/vedute/skeleton'
import dailyIcon from '@/assets/task-icons/daily_dialogue.svg'
import weeklyIcon from '@/assets/task-icons/weekly_practice.svg'
import { TaskCard, TaskCardSkeleton, TaskProgress } from '@/components/vedute/task-card'

export function OverlayExamples() {
  const [dialog, setDialog] = useState<'delete' | 'disabled' | 'pending' | 'error' | 'notice' | null>(null)
  // A pending confirmation cannot be dismissed. Simulate completion locally.
  useEffect(() => {
    if (dialog !== 'pending') return
    const timer = window.setTimeout(() => setDialog('error'), 2000)
    return () => window.clearTimeout(timer)
  }, [dialog])

  const items = [
    { label: '編輯草稿', icon: Pencil, disabled: true, onSelect: () => {} },
    { label: '刪除草稿', icon: Archive, destructive: true, onSelect: () => setDialog('delete') },
  ]
  return (
    <section aria-labelledby="overlays" className="grid gap-3 border-t border-ink-faint pt-3">
      <h2 id="overlays" className="type-h3">說明、選單與確認框</h2>
      <div className="flex flex-wrap items-center gap-2">
        <InfoHint standalone label="草稿說明">可稍後繼續編輯。</InfoHint>
        <InfoHint standalone kind="warn" label="草稿警告">尚未儲存。</InfoHint>
        <InfoHint standalone kind="privacy" label="草稿權限">只有你看得到。</InfoHint>
        <IconPopover label="查詢結果" icon={Search}>找不到草稿。</IconPopover>
        <IconPopover label="查詢停用" icon={Search} disabled>無法查詢。</IconPopover>
        <MoreMenu label="草稿操作" items={items} />
        <MoreMenu label="草稿操作停用" items={items} disabled />
      </div>
      <div className="flex flex-wrap gap-2">
        <Button variant="destructive" onClick={() => setDialog('delete')}>刪除範例</Button>
        <Button variant="quiet" onClick={() => setDialog('disabled')}>確認停用</Button>
        <Button variant="quiet" onClick={() => setDialog('pending')}>處理中與失敗</Button>
        <Button variant="quiet" onClick={() => setDialog('notice')}>僅告知</Button>
      </div>
      <ConfirmDialog open={dialog !== null} onOpenChange={() => setDialog(null)}
        title={dialog === 'notice' ? '尚無草稿' : '刪除草稿？'}
        description={dialog === 'notice' ? '請先新增草稿。' : '這項操作無法復原。'}
        confirmLabel={dialog === 'notice' ? '知道了' : '確認刪除'}
        pending={dialog === 'pending'}
        destructive={dialog === 'delete'} confirmDisabled={dialog === 'disabled'}
        acknowledgeOnly={dialog === 'notice'} error={dialog === 'error' ? new Error() : undefined}
        onConfirm={() => setDialog(null)}>
        {dialog !== 'notice' && <ConfirmFact label="標題">自由與責任</ConfirmFact>}
      </ConfirmDialog>
    </section>
  )
}

export function ActivityExamples() {
  const [preview, setPreview] = useState(false)
  const [claimed, setClaimed] = useState(false)
  const reward = { reward: '10 點', actionLabel: '領取獎勵', onClaim: () => setClaimed(true) }
  return (
    <>
      <section aria-labelledby="dialogue" className="flex flex-col gap-3 border-t border-ink-faint pt-3">
        <h2 id="dialogue" className="type-h3">對話</h2>
        <DialogueBubble speaker="socrates" label="蘇格拉底">你怎麼理解自由？</DialogueBubble>
        <DialogueBubble speaker="student" label="我" currentLabel="目前回合">我可以自己做決定。</DialogueBubble>
        <DialogueInput><textarea aria-label="回覆" placeholder="寫下想法" /></DialogueInput>
      </section>
      <section aria-labelledby="character" className="grid gap-3 border-t border-ink-faint pt-3">
        <h2 id="character" className="type-h3">角色</h2>
        <div className="flex flex-wrap items-center gap-3">
          <Button variant="quiet" aria-expanded={preview} onClick={() => setPreview(!preview)}>
            {preview ? '收合角色' : '預覽角色造型'}
          </Button>
          <Button asChild variant="link"><a href="/__design/companion">前往角色試裝台</a></Button>
        </div>
        {preview && (
          <>
            <p className="type-note">長袍、涼鞋與橄欖冠</p>
            <Companion outfit={{ clothes: 'robe_classic', shoes: 'sandals', accessory: null, hat: 'olive_wreath' }} />
          </>
        )}
      </section>
      <section aria-labelledby="tasks" className="grid gap-3 border-t border-ink-faint pt-3">
        <h2 id="tasks" className="type-h3">任務與進度</h2>
        <TaskProgress label="任務進度" value={2} total={3} />
        <div className="grid gap-3 md:grid-cols-2">
          <TaskCard {...reward} icon={dailyIcon} title="完成討論" progress="1 / 2" state="incomplete" disabled statusLabel="未完成" />
          <TaskCard {...reward} icon={dailyIcon} title="完成反思" progress="1 / 1" state={claimed ? 'claimed' : 'ready'}
            disabled={claimed} statusLabel={claimed ? '已領取' : '可領取'} />
          <TaskCard {...reward} icon={dailyIcon} title="加入教室" progress="1 / 1" state="claimed" disabled statusLabel="已領取" />
          <SkeletonRegion loadingLabel="正在載入任務"><TaskCardSkeleton /></SkeletonRegion>
        </div>
        <TaskCard {...reward} row icon={weeklyIcon} title="每週練習" progress="3 / 3" state="ready" disabled
          actionLabel="領取中…" statusLabel="處理中" />
      </section>
    </>
  )
}
