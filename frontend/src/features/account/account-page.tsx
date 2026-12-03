import { useSearchParams } from 'react-router'
import { useAuth } from '@/auth/auth-context'
import { Page } from '@/components/page'
import { InfoHint } from '@/components/vedute/info-hint'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/vedute/tabs'
import { PersonalDashboardContent } from '@/features/dashboard/personal-dashboard-page'
import { PrivacySettingsSection } from '@/features/dashboard/privacy-settings'
import { ProfileForm } from '@/features/dashboard/profile-form'
import { StudentProfile } from '@/features/account/student-profile'
import { useT } from '@/i18n'

/**
 * 個人檔案／帳號頁（S-18、F-41.17）：
 * - 學生：主標題為「個人檔案」，下方以 Vedute Tabs 分成「個人檔案」「統計資料」「隱私設定」三個頁籤。
 * - 教師與管理者：主標題維持「帳號」，維持原本的「個人設定」表單（顯示名稱、更改密碼與唯讀帳號資訊）。
 */
const TABS = ['settings', 'stats', 'privacy'] as const
type Tab = (typeof TABS)[number]
const isTab = (value: string | null): value is Tab => TABS.includes(value as Tab)

export function AccountPage() {
  const t = useT()
  const auth = useAuth()
  // 頁籤寫在網址（?tab=stats），可以直接連到統計資料或隱私設定；預設的個人檔案不加參數。
  const [params, setParams] = useSearchParams()
  const tabParam = params.get('tab')
  const tab: Tab = isTab(tabParam) ? tabParam : 'settings'
  const selectTab = (value: string) => {
    setParams((prev) => {
      const next = new URLSearchParams(prev)
      if (value === 'settings') next.delete('tab')
      else next.set('tab', value)
      return next
    }, { replace: true })
  }
  if (auth.status !== 'authed') return null

  if (auth.me.roles.student) {
    return (
      <Page title={t('account.profileTitle')}>
        <Tabs value={tab} onValueChange={selectTab} className="space-y-6">
          <div className="flex items-center justify-between gap-3">
            <TabsList aria-label={t('account.tabs.label')}>
              <TabsTrigger value="settings">{t('account.tabs.settings')}</TabsTrigger>
              <TabsTrigger value="stats">{t('account.tabs.stats')}</TabsTrigger>
              <TabsTrigger value="privacy">{t('account.tabs.privacy')}</TabsTrigger>
            </TabsList>
            {/* 誰看得到這一頁的資料：收在頁籤列右側的說明圖示，不佔版面 */}
            <InfoHint label={t('common.hint.info')} className="mr-1.5">
              {tab === 'settings' && t('account.profile.privacyNote')}
              {tab === 'stats' && t('dashboard.me.privacyNote')}
              {tab === 'privacy' && (
                <span className="flex flex-col gap-1.5">
                  <span>{t('privacy.banner')}</span>
                  <span>{t('privacy.teacherNote')}</span>
                </span>
              )}
            </InfoHint>
          </div>

          <TabsContent value="settings">
            <StudentProfile />
          </TabsContent>

          <TabsContent value="stats">
            <PersonalDashboardContent />
          </TabsContent>

          <TabsContent value="privacy">
            <PrivacySettingsSection />
          </TabsContent>
        </Tabs>
      </Page>
    )
  }

  return (
    <Page title={t('account.title')}>
      <ProfileForm />
    </Page>
  )
}
