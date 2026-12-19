import { renderToStaticMarkup } from 'react-dom/server'
import { afterEach, expect, test, vi } from 'vitest'
import ErrorBoundary from './ErrorBoundary.tsx'

afterEach(() => {
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
})

function stubLanguage(language: 'ar' | 'en' | null) {
  vi.stubGlobal('localStorage', {
    getItem: (key: string) => {
      if (key === 'safqa.ui' && language !== null) return JSON.stringify({ language })
      return null
    },
    setItem: () => {},
    removeItem: () => {},
  })
}

test('ErrorBoundary renders its children when nothing throws', () => {
  stubLanguage('en')

  const html = renderToStaticMarkup(
    <ErrorBoundary>
      <span>All good</span>
    </ErrorBoundary>,
  )

  expect(html).toContain('All good')
  expect(html).not.toContain('Something went wrong')
  expect(html).not.toContain('حدث خطأ ما')
})

test('ErrorBoundary renders the Arabic RTL fallback after an error', () => {
  stubLanguage('ar')
  const boundary = new ErrorBoundary({ children: <span>Hidden</span> })
  boundary.state = ErrorBoundary.getDerivedStateFromError()

  const html = renderToStaticMarkup(boundary.render())

  expect(html).toContain('dir="rtl"')
  expect(html).toContain('حدث خطأ ما')
  expect(html).toContain('أعد التحميل للمتابعة. المبيعات المحفوظة آمنة.')
  expect(html).toContain('إعادة التحميل')
  expect(html).not.toContain('Hidden')
})

test('ErrorBoundary renders the English LTR fallback after an error', () => {
  stubLanguage('en')
  const boundary = new ErrorBoundary({ children: <span>Hidden</span> })
  boundary.state = ErrorBoundary.getDerivedStateFromError()

  const html = renderToStaticMarkup(boundary.render())

  expect(html).toContain('dir="ltr"')
  expect(html).toContain('Something went wrong')
  expect(html).toContain('Reload to continue. Saved sales are safe.')
  expect(html).toContain('Reload')
  expect(html).not.toContain('Hidden')
})

test('ErrorBoundary logs caught errors without throwing', () => {
  const spy = vi.spyOn(console, 'error').mockImplementation(() => {})
  const boundary = new ErrorBoundary({ children: null })
  const error = new Error('boom')

  boundary.componentDidCatch(error, { componentStack: 'in SalesPage' })

  expect(spy).toHaveBeenCalledWith(error, 'in SalesPage')
})
