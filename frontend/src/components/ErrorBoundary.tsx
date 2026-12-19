import { Component } from 'react'
import type { ErrorInfo, ReactNode } from 'react'
import { loadLocalLanguage } from '../config'

const FALLBACK_TEXT = {
  ar: {
    title: 'حدث خطأ ما',
    body: 'أعد التحميل للمتابعة. المبيعات المحفوظة آمنة.',
    reload: 'إعادة التحميل',
  },
  en: {
    title: 'Something went wrong',
    body: 'Reload to continue. Saved sales are safe.',
    reload: 'Reload',
  },
} as const

interface ErrorBoundaryProps {
  children: ReactNode
}

interface ErrorBoundaryState {
  hasError: boolean
}

export default class ErrorBoundary extends Component<ErrorBoundaryProps, ErrorBoundaryState> {
  override state: ErrorBoundaryState = { hasError: false }

  static getDerivedStateFromError(): ErrorBoundaryState {
    return { hasError: true }
  }

  override componentDidCatch(error: Error, info: ErrorInfo) {
    // No frontend failure-log write command exists, so report to the console.
    console.error(error, info.componentStack)
  }

  override render() {
    if (!this.state.hasError) return this.props.children

    const lang = loadLocalLanguage() ?? 'ar'
    const dir = lang === 'ar' ? 'rtl' : 'ltr'
    const copy = FALLBACK_TEXT[lang]

    return (
      <div
        dir={dir}
        lang={lang}
        className="flex min-h-screen items-center justify-center bg-base-100 p-4 text-base-content"
      >
        <div className="card w-full max-w-md bg-base-200">
          <div className="card-body">
            <h1 className="card-title">{copy.title}</h1>
            <p>{copy.body}</p>
            <div className="card-actions justify-end">
              <button
                type="button"
                className="btn btn-primary"
                onClick={() => window.location.reload()}
              >
                {copy.reload}
              </button>
            </div>
          </div>
        </div>
      </div>
    )
  }
}
