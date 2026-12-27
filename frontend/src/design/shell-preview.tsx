import { useRef, useState } from 'react'
import { MemoryRouter, useLocation } from 'react-router'
import { sites } from '@/components/vedute/entry/plan'
import { Select } from '@/components/vedute/select'
import {
  AREAS_BY_ROLE, ROLE_HOME, AreaSubTabs, BackHeader, Colophon, PageHeader, PageTitle, PlanSheet,
  Sidebar, SidebarDrawer, TabBar, Topbar, resolveAreaSubTabs, resolveCurrentArea,
  type ShellRole,
} from '@/components/vedute/shell'
import { useMediaQuery } from '@/hooks/use-media-query'
import { useT } from '@/i18n'
import type { Me } from '@/lib/types'

const roles = [
  { value: 'student', label: '學生' },
  { value: 'teacher', label: '教師' },
  { value: 'admin', label: '管理者' },
] as const

export function ShellPreview() {
  const [role, setRole] = useState<ShellRole>('student')
  const mobile = useMediaQuery('(max-width: 767px)')
  const tablet = useMediaQuery('(min-width: 768px) and (max-width: 1023px)')
  return (
    <section aria-labelledby="shell" className="grid gap-4 border-t border-ink pt-6">
      <h2 id="shell" className="type-h1">Vedute 殼層</h2>
      <Select label="預覽角色" options={roles} value={role}
        onValueChange={(value) => setRole(value as ShellRole)} />
      {/* Keep navigation inside the preview, independent of the app and its session. */}
      <MemoryRouter key={role} initialEntries={[ROLE_HOME[role]]}>
        {/* Remount on breakpoint changes to release the sheet or drawer focus trap. */}
        <ShellExample key={mobile ? 'mobile' : tablet ? 'tablet' : 'desktop'} role={role} />
      </MemoryRouter>
    </section>
  )
}

function ShellExample({ role }: { role: ShellRole }) {
  const t = useT()
  const { pathname, hash } = useLocation()
  const [drawerOpen, setDrawerOpen] = useState(false)
  const [sheetOpen, setSheetOpen] = useState(false)
  const menu = useRef<HTMLButtonElement>(null)
  const trigger = useRef<HTMLElement>(null)
  const areas = AREAS_BY_ROLE[role]
  const area = resolveCurrentArea(role, pathname, hash) ?? areas[0]
  if (!area) return null
  const tabs = resolveAreaSubTabs(area, pathname)
  const navigation = { role, areas, currentArea: area }
  const me: Me = {
    id: '00000000-0000-4000-8000-000000000001', email: 'demo@example.com',
    display_name: '範例', language: 'zh-TW', classrooms: [],
    must_change_password: false, can_change_password: true, is_admin: role === 'admin',
    roles: { student: role === 'student', teacher: role === 'teacher', admin: role === 'admin' },
  }

  function openSheet(element: HTMLElement | null) {
    trigger.current = element
    setSheetOpen(true)
  }

  return (
    <>
      <div className="border border-ink-faint">
        <Topbar me={me} role={role} area={area} points={12} menuButtonRef={menu}
          drawerOpen={drawerOpen} onOpenDrawer={() => setDrawerOpen(true)}
          sheetOpen={sheetOpen} onOpenSheet={openSheet} languageDisabled />
        <div className="flex">
          <Sidebar {...navigation} className="hidden lg:flex" />
          <div className="min-w-0 flex-1">
            <PageHeader area={area} title={t(area.labelKey)} asHeading={false} />
            {tabs && <AreaSubTabs tabs={tabs} pathname={pathname} />}
            <PageTitle className="p-4" title="討論清單" note="尚無討論。" />
            <Colophon showReportLink={role !== 'admin'} />
          </div>
        </div>
        <div className="md:hidden [&>nav]:static">
          <TabBar {...navigation} sheetOpen={sheetOpen} onOpenSheet={openSheet} />
        </div>
      </div>
      <BackHeader backTo={area.to} backLabel="返回清單" title="自由與責任"
        numeral={area.numeral} inscription={sites[area.building].la} />
      <SidebarDrawer {...navigation} open={drawerOpen} onClose={() => setDrawerOpen(false)} returnFocusTo={menu} />
      <PlanSheet {...navigation} open={sheetOpen} onClose={() => setSheetOpen(false)} returnFocusTo={trigger} />
    </>
  )
}
