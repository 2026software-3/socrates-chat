import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { cn } from 'cn'
import { useLocation } from 'react-router'
import { useAuth } from '@/auth/auth-context'
import { useSignOut } from '@/auth/use-sign-out'
import type { NavItem } from '@/app/feature'
import { useOnboarding } from '@/app/onboarding'
import {
  AREAS_BY_ROLE,
  AreaSubTabs,
  BackHeader,
  Colophon,
  PageHeader as VedutePageHeader,
  PlanSheet,
  ShellHeaderContext,
  Sidebar,
  SidebarDrawer,
  TabBar,
  Topbar,
  resolveAreaSubTabs,
  resolveCurrentArea,
  resolveFocusConfig,
  resolveShellRole,
  type ConversationWorkspaceMode,
  type ShellHeaderContextValue,
} from '@/components/vedute/shell'
import { useToast } from '@/components/vedute/toast-context'
import { arrive } from '@/components/vedute/entry/passage'
import { sites } from '@/components/vedute/entry/plan'
import type { Outfit } from '@/components/vedute/companion/parts-index'
import { WorkspaceContext } from '@/components/page'
import { StudentAvatarContext, StudentPointsContext } from '@/components/vedute/shell/shell-context'
import { AiJobsIndicator } from '@/features/jobs/ai-jobs-indicator'
import { AnnouncementBar } from '@/features/announcements/announcement-banner'
import { NotificationBanner } from '@/features/notifications/notification-banner'
import { AiUsageMeter } from '@/features/usage/ai-usage-meter'
import { useMediaQuery } from '@/hooks/use-media-query'
import { errorText, useI18n } from '@/i18n'
import type { Lang } from '@/i18n/define'
import { api } from '@/lib/api'
import type { Me } from '@/lib/types'
import { useFetch } from '@/lib/use-fetch'

export function Layout({ me, children }: { me: Me; nav?: NavItem[]; children: ReactNode }) {
  const { lang, setLang, t } = useI18n()
  const auth = useAuth()
  const signOut = useSignOut()
  const toast = useToast()
  const { pathname, hash, state } = useLocation()

  const role = resolveShellRole(pathname, me.roles)
  const areas = AREAS_BY_ROLE[role]
  const currentArea = resolveCurrentArea(role, pathname, hash)
  const subTabs = resolveAreaSubTabs(currentArea, pathname)
  const focusConfig = resolveFocusConfig(pathname, role, hash)

  const onboarding = useOnboarding(me, role === 'student')

  const locationKey = `${pathname}${hash}`
  const isMobile = useMediaQuery('(max-width: 767px)', true)
  const isTablet = useMediaQuery('(min-width: 768px) and (max-width: 1023px)', true)
  const [drawerAt, setDrawerAt] = useState<string | null>(null)
  const [sheetAt, setSheetAt] = useState<string | null>(null)
  const drawerOpen = drawerAt === locationKey && isTablet
  const sheetOpen = sheetAt === locationKey && isMobile
  const [savingLang, setSavingLang] = useState(false)
  const [headerSlot, setHeaderSlot] = useState<HTMLDivElement | null>(null)
  const [pageHeaderCount, setPageHeaderCount] = useState(0)
  const [focusTitle, setFocusTitle] = useState<string | null>(null)
  const [focusDetail, setFocusDetail] = useState<string | null>(null)
  const [focusActions, setFocusActions] = useState<HTMLDivElement | null>(null)
  const [conversationWorkspace, setConversationWorkspace] = useState<ConversationWorkspaceMode | null>(null)

  useEffect(() => {
    if (typeof window.matchMedia !== 'function') return
    const mqMobile = window.matchMedia('(max-width: 767px)')
    const mqTablet = window.matchMedia('(min-width: 768px) and (max-width: 1023px)')
    const onMobileChange = () => {
      if (!mqMobile.matches) setSheetAt(null)
    }
    const onTabletChange = () => {
      if (!mqTablet.matches) setDrawerAt(null)
    }
    mqMobile.addEventListener('change', onMobileChange)
    mqTablet.addEventListener('change', onTabletChange)
    return () => {
      mqMobile.removeEventListener('change', onMobileChange)
      mqTablet.removeEventListener('change', onTabletChange)
    }
  }, [])

  const menuButtonRef = useRef<HTMLButtonElement>(null)
  const sheetTriggerRef = useRef<HTMLElement | null>(null)
  const mainRef = useRef<HTMLElement>(null)
  useLayoutEffect(() => arrive(mainRef.current), []) // 剛從入口登入時才有動作

  const balance = useFetch<{ balance: number }>(
    role === 'student' && focusConfig === null ? '/api/points' : null,
  )

  const { data: outfits, error: outfitsError, reload: reloadOutfits } = useFetch<(Outfit & { active: boolean })[]>(
    me.roles.student && focusConfig === null ? '/api/outfits' : null,
  )
  const avatar = useMemo(() => ({
    outfit: outfits?.find(({ active }) => active) ?? (me.roles.student && !outfits && !outfitsError ? 'loading' as const : null),
    reload: reloadOutfits,
  }), [me.roles.student, outfits, outfitsError, reloadOutfits])

  const handleOpenDrawer = useCallback(() => {
    setDrawerAt(locationKey)
  }, [locationKey])

  const handleCloseDrawer = useCallback(() => {
    setDrawerAt(null)
  }, [])

  const handleOpenSheet = useCallback(
    (trigger: HTMLElement | null) => {
      sheetTriggerRef.current = trigger
      setSheetAt(locationKey)
    },
    [locationKey],
  )

  const handleCloseSheet = useCallback(() => {
    setSheetAt(null)
  }, [])

  const registerPageHeader = useCallback(() => {
    setPageHeaderCount((c) => c + 1)
    return () => setPageHeaderCount((c) => Math.max(0, c - 1))
  }, [])

  const handleSelectLanguage = useCallback(
    async (next: Lang) => {
      const previous = lang
      setLang(next)
      setSavingLang(true)
      try {
        const updated = await api.patch<Me>('/api/me', { language: next })
        auth.update(updated)
      } catch (error) {
        setLang(previous)
        toast.error(errorText(t, error))
      } finally {
        setSavingLang(false)
      }
    },
    [auth, lang, setLang, t, toast],
  )

  const workspace =
    role === 'student' ? null : t(role === 'admin' ? 'nav.workspace.admin' : 'nav.workspace.teacher')

  const shellHeaderValue = useMemo<ShellHeaderContextValue>(
    () => ({
      mode: focusConfig ? 'focus' : 'work',
      area: currentArea,
      headerSlot,
      registerPageHeader,
      setFocusTitle,
      setFocusDetail,
      focusActions,
      setConversationWorkspace,
    }),
    [focusConfig, currentArea, headerSlot, registerPageHeader, focusActions],
  )

  const showNotifications = me.roles.student || me.roles.teacher
  const showReportLink = me.roles.student || me.roles.teacher

  if (focusConfig) {
    const focusBuilding = sites[focusConfig.building]
    const isConversation = /^\/conversations\/[^/]+$/.test(pathname)
    const isArgumentTree = /^\/conversations\/[^/]+\/argument-tree$/.test(pathname)
    const wideConversation = isConversation && conversationWorkspace !== null
    const activeConversation = wideConversation && conversationWorkspace === 'active'
    // LOCAL RESEARCH ONLY: exclude this width override from product delivery.
    const localScores = import.meta.env.DEV && ['localhost', '127.0.0.1', '[::1]'].includes(window.location.hostname)
      && new URLSearchParams(window.location.search).get('addcDebug') === '1'
    return (
      <WorkspaceContext.Provider value={workspace}>
        <ShellHeaderContext.Provider value={shellHeaderValue}>
          <div className={activeConversation ? 'flex h-dvh flex-col bg-surface' : 'flex min-h-svh flex-col bg-surface'}>
            <BackHeader
              backTo={focusConfig.backTo}
              backState={isConversation ? state : undefined}
              backLabel={t(focusConfig.backLabelKey)}
              title={focusTitle ?? t(focusConfig.titleKey)}
              numeral={focusConfig.numeral}
              inscription={focusBuilding.la}
              detail={focusDetail ?? t('shell.focus.zeusDetail')}
              className={wideConversation ? 'min-h-16 border-paper-deep px-6 py-0 md:py-0 lg:min-h-18 lg:px-9 [&>p]:type-h1' : undefined}
              trailing={activeConversation ? <div ref={setFocusActions} className="hidden items-center gap-3 lg:flex" /> : undefined}
            />
            <AiJobsIndicator />
            <div className="mx-auto flex w-full max-w-[760px] flex-col gap-2 px-4 pt-3 empty:hidden">
              <AnnouncementBar />
              {showNotifications ? <NotificationBanner key={me.id} /> : null}
            </div>
            <main
              className={
                wideConversation
                  ? 'mx-auto flex min-h-0 w-full flex-1 flex-col'
                  : isConversation
                  ? localScores ? 'mx-auto flex min-h-0 w-full max-w-[1200px] flex-1 flex-col' : 'mx-auto flex min-h-0 w-full max-w-[760px] flex-1 flex-col'
                  : cn('mx-auto w-full max-w-[760px] flex-1 px-4 py-6 md:px-6 md:py-8', isArgumentTree && 'lg:max-w-[1200px]')
              }
            >
              {children}
            </main>
            {onboarding.guide}
          </div>
        </ShellHeaderContext.Provider>
      </WorkspaceContext.Provider>
    )
  }

  const sidebarExtra = (
    <div className="w-full">
      <AiUsageMeter />
    </div>
  )

  return (
    <WorkspaceContext.Provider value={workspace}>
      <ShellHeaderContext.Provider value={shellHeaderValue}>
        <div className="flex min-h-svh flex-col bg-paper">
          <Topbar
            me={me}
            role={role}
            area={currentArea}
            points={balance.error ? null : balance.data?.balance}
            outfit={avatar.outfit}
            drawerOpen={drawerOpen}
            sheetOpen={sheetOpen}
            onOpenDrawer={handleOpenDrawer}
            onOpenSheet={handleOpenSheet}
            menuButtonRef={menuButtonRef}
            onSelectLanguage={(next) => void handleSelectLanguage(next)}
            languageDisabled={savingLang}
            onLogout={() => void signOut()}
          />

          <div className="flex min-h-0 flex-1">
            <div data-guide-shell="" className="vedute-sidebar-fixed hidden shrink-0 border-r border-ink-faint bg-paper lg:block">
              <aside className="sticky top-13 h-[calc(100svh-52px)] overflow-x-hidden overflow-y-auto">
                <Sidebar
                  areas={areas}
                  currentArea={currentArea}
                  footerExtra={sidebarExtra}
                  className="border-r-0"
                />
              </aside>
            </div>

            <SidebarDrawer
              open={drawerOpen}
              onClose={handleCloseDrawer}
              returnFocusTo={menuButtonRef}
              areas={areas}
              currentArea={currentArea}
              footerExtra={sidebarExtra}
            />

            <div className="vedute-work-main flex min-w-0 flex-1 flex-col bg-surface">
              <main ref={mainRef} tabIndex={-1} className="flex min-w-0 flex-1 flex-col outline-none">
                <AiJobsIndicator />
                <div ref={setHeaderSlot} data-vedute-header-slot="" className="empty:hidden" />
                {pageHeaderCount === 0 && currentArea && (
                  <VedutePageHeader
                    title={t(currentArea.labelKey)}
                    area={currentArea}
                    asHeading={false}
                  />
                )}

                {subTabs && <AreaSubTabs tabs={subTabs} pathname={pathname} />}

                <div className="flex w-full flex-col gap-2 px-4 pt-4 empty:hidden md:px-7 lg:px-10">
                  <AnnouncementBar />
                  {showNotifications ? <NotificationBanner key={me.id} /> : null}
                </div>

                <div className="w-full flex-1 px-4 py-6 md:px-7 md:py-8 lg:px-10">
                  <StudentPointsContext.Provider value={role === 'student' ? balance : null}>
                    <StudentAvatarContext.Provider value={avatar}>{children}</StudentAvatarContext.Provider>
                  </StudentPointsContext.Provider>
                </div>
              </main>

              <Colophon showReportLink={showReportLink} onOpenGuide={onboarding.replay} />
            </div>
          </div>

          <TabBar
            role={role}
            areas={areas}
            currentArea={currentArea}
            sheetOpen={sheetOpen}
            onOpenSheet={handleOpenSheet}
          />
          <PlanSheet
            open={sheetOpen}
            role={role}
            areas={areas}
            currentArea={currentArea}
            onClose={handleCloseSheet}
            returnFocusTo={sheetTriggerRef}
          />
          {onboarding.guide}
        </div>
      </ShellHeaderContext.Provider>
    </WorkspaceContext.Provider>
  )
}
