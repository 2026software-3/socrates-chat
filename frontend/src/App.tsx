import type { ReactNode } from 'react'
import { createBrowserRouter, RouterProvider } from 'react-router'
import { AppRoutes } from '@/app/routes'
import { ToastScope } from '@/app/toast-scope'
import { AuthProvider, useAuth } from '@/auth/auth-context'
import { ErrorBlock } from '@/components/page'
import { TooltipProvider } from '@/components/ui/tooltip'
import { I18nProvider } from '@/i18n'
import { AiJobsProvider } from '@/lib/ai-jobs'

function JobsScope({ children }: { children: ReactNode }) {
  const auth = useAuth()
  return <AiJobsProvider userKey={auth.status === 'authed' ? auth.me.id : undefined}>{children}</AiJobsProvider>
}

/** One route holding every page: pages keep their own <Routes>, and useBlocker needs a data router. */
const router = createBrowserRouter([{
  path: '*',
  element: <AppRoutes />,
  // Without this, React Router shows the error message and stack trace.
  errorElement: <div className="p-4"><ErrorBlock error={undefined} onRetry={() => window.location.reload()} /></div>,
}])

export default function App() {
  return (
    <I18nProvider>
      <AuthProvider>
        <TooltipProvider>
          <ToastScope>
            <JobsScope>
              <RouterProvider router={router} />
            </JobsScope>
          </ToastScope>
        </TooltipProvider>
      </AuthProvider>
    </I18nProvider>
  )
}
