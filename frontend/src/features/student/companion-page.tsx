import { useState } from 'react'
import { cn } from 'cn'
import { Check, LogOut, Pencil, Share2, Shirt, X } from 'lucide-react'
import { Link } from 'react-router'
import image from '@/assets/socrates-preview.png'
import { PageHeader } from '@/components/page'
import { Alert } from '@/components/vedute/alert'
import { Button } from '@/components/vedute/button'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/vedute/tabs'
import { useT } from '@/i18n'

const outfits = ['1', '2', '3']
const categories = ['clothes', 'shoes', 'hats', 'accessories'] as const

export function CompanionPage({ dressing = false }: { dressing?: boolean }) {
  const t = useT()
  const [outfit, setOutfit] = useState('1')

  return (
    <>
      <PageHeader title={t('shell.area.student.companion')} description={t('companion.description')} />
      <div className="md:-mx-1 lg:-mx-2">
        <Tabs value={outfit} onValueChange={setOutfit}
          className={cn('gap-3 border border-ink-faint bg-paper p-3 md:grid md:grid-cols-2 md:p-4', !dressing && 'lg:grid-cols-3')}>
          <TabsList aria-label={t('companion.looks')}
            className={cn('self-center md:justify-self-start', !dressing && 'lg:col-start-3 lg:row-start-1 lg:justify-self-end')}>
            {outfits.map((number) => <TabsTrigger key={number} value={number}>{t('companion.look', { number })}</TabsTrigger>)}
          </TabsList>
          {dressing ? (
            <div className="flex flex-wrap gap-2 md:justify-end">
              <Button variant="quiet" asChild><Link to="/companion"><LogOut aria-hidden="true" />{t('companion.exit')}</Link></Button>
              <Button variant="quiet" disabled><X aria-hidden="true" />{t('companion.clear')}</Button>
              <Button disabled>{t('companion.save')}<Check aria-hidden="true" /></Button>
            </div>
          ) : (
            <div className="order-last flex flex-wrap justify-center gap-2 md:order-none md:justify-end lg:contents"><CompanionActions /></div>
          )}
          {outfits.map((number) => (
            <TabsContent key={number} value={number}
              className={cn('md:col-span-2', !dressing && 'lg:col-span-1 lg:col-start-2 lg:row-start-2')}>
              <img src={image} alt={t('companion.base')} width={351} height={659}
                className={dressing ? 'mx-auto h-70 w-auto md:h-84 lg:h-100' : 'mx-auto h-70 w-auto md:h-82 lg:h-120'} />
            </TabsContent>
          ))}
        </Tabs>
        {dressing && <DressingCategories />}
        <Alert className="mt-4">{t(dressing ? 'companion.dressNotice' : 'companion.previewNotice')}</Alert>
      </div>
    </>
  )
}

function CompanionActions() {
  const t = useT()
  return (
    <>
      <Button className="lg:col-start-3 lg:row-start-2 lg:self-start lg:justify-self-end" asChild>
        <Link to="/companion/dress">{t('companion.edit')}<Pencil aria-hidden="true" /></Link>
      </Button>
      <Button className="lg:col-start-1 lg:row-start-1 lg:justify-self-start" disabled>
        {t('companion.share')}<Share2 aria-hidden="true" />
      </Button>
    </>
  )
}

function DressingCategories() {
  const t = useT()
  return (
    <Tabs defaultValue="hats" className="gap-0 border border-t-0 border-ink-faint bg-paper">
      <TabsList aria-label={t('companion.categories')} className="mx-3">
        {categories.map((category) => <TabsTrigger key={category} value={category}>{t(`companion.${category}`)}</TabsTrigger>)}
      </TabsList>
      {categories.map((category) => (
        <TabsContent key={category} value={category} className="space-y-3 border-t border-ink-faint bg-paper-deep p-3 md:p-4">
          <p className="type-note text-ink-soft">{t('companion.partsUnavailable')}</p>
          <div className="grid grid-cols-2 gap-3 md:grid-cols-4 lg:grid-cols-6">
            {['equip', 'remove'].map((action) => (
              <div key={action} className="flex flex-col items-center gap-3 border border-ink-faint bg-paper p-3">
                <div className="grid size-16 place-items-center bg-paper-deep" aria-hidden="true"><Shirt className="size-6 text-ink-soft" /></div>
                <Button className="w-full" variant="quiet" disabled>{t(action === 'equip' ? 'companion.equip' : 'companion.remove')}</Button>
              </div>
            ))}
          </div>
        </TabsContent>
      ))}
    </Tabs>
  )
}
