import type { ReactNode } from 'react'
import { renderToStaticMarkup } from 'react-dom/server'
import { beforeEach, expect, test, vi } from 'vitest'
import { apiErrorSchema, parseCommandOutput } from '../api/contracts'
import { DesktopInvokeError } from '../api/desktopInvoke'
import { ar } from '../i18n/ar'
import { LanguageContext, type LanguageContextValue } from '../i18n/context'
import { en } from '../i18n/en'
import { findElement, live } from '../test/liveRender'
import ProductsPage from './ProductsPage'

// The owner presses "Turn on" in the product list. There is no browser here, so React's state hooks keep
// their values between two server renders (see test/liveRender.ts) and the list is kept as the page drew it,
// so the test can find the button and press it. What the page says is caught at the red banner.
const shown = vi.hoisted(() => ({
  list: null as unknown,
  products: [] as unknown[],
  setActive: undefined as unknown as (id: number, isActive: boolean) => Promise<unknown>,
  showError: undefined as unknown as (message: string) => void,
}))

vi.mock('react', async (importOriginal) => {
  const { live: hooks } = await import('../test/liveRender')
  return { ...(await importOriginal<typeof import('react')>()), ...hooks.hooks }
})
vi.mock('../auth/AuthContext', () => ({
  useAuth: () => ({ isAdmin: true }),
}))
vi.mock('../components/useBanner', () => ({
  useBanner: () => ({ showError: (m: string) => shown.showError(m), showWarning: () => {}, clearError: () => {} }),
}))
vi.mock('../components/useEmptyText', () => ({ useEmptyText: () => () => 'Nothing here' }))
vi.mock('../settings/ShopSettingsProvider', () => ({
  useShopSettings: () => ({ settings: { timeZone: 'UTC' } }),
}))
vi.mock('../hooks', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../hooks')>()),
  useLoad: () => ({ data: shown.products, loading: false, error: null, reload: async () => {} }),
}))
vi.mock('../components/ui', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../components/ui')>()),
  Async: ({ children }: { children: ReactNode }) => { shown.list = children; return children },
}))
vi.mock('../api/client', async (importOriginal) => {
  const original = await importOriginal<typeof import('../api/client')>()
  return { ...original, api: { ...original.api, productSetActive: (id: number, isActive: boolean) => shown.setActive(id, isActive) } }
})

const english: LanguageContextValue = {
  lang: 'en', t: en, dir: 'ltr', currency: 'USD', setLanguage: () => {}, toggleLanguage: () => {},
}
const arabic: LanguageContextValue = { ...english, lang: 'ar', t: ar, dir: 'rtl', currency: 'SAR' }

// Tea lost its only size (it never sold, so the size was really deleted) and is switched off.
const TEA_WITHOUT_SIZES = {
  id: 1, name: 'Tea', category: 'Drinks', price: '1.00', is_active: false,
  created_at: '2026-11-22T10:00:00.000000Z', updated_at: '2026-11-22T10:00:00.000000Z', variants: [],
}

// What Rust sends back for product_save and product_set_active on a product with no active size.
function needsSizeRefusal() {
  return new DesktopInvokeError({
    kind: 'backend',
    error: apiErrorSchema.parse({
      code: 'validation',
      message: 'Check the supplied values.',
      fields: { variants: ['An active product requires an active variant.'] },
    }),
  })
}

function showAndPressTurnOn(language: LanguageContextValue) {
  const draw = () => {
    live.begin()
    renderToStaticMarkup(
      <LanguageContext.Provider value={language}>
        <ProductsPage />
      </LanguageContext.Provider>,
    )
  }
  live.onChange(draw)
  draw()
  const button = findElement(shown.list, (element) => element.type === 'button' && element.props?.children === language.t.actions.activateProduct)
  expect(button, 'the Turn on button').not.toBeNull()
  ;(button!.props!.onClick as () => void)()
}

beforeEach(() => {
  live.reset()
  shown.list = null
  shown.products = parseCommandOutput('products_list', [TEA_WITHOUT_SIZES])
  shown.setActive = vi.fn(async () => ({}))
  shown.showError = vi.fn()
})

test('turning on a product with no sizes tells the owner it needs a size, in English', async () => {
  shown.setActive = vi.fn(async () => { throw needsSizeRefusal() })
  showAndPressTurnOn(english)

  await vi.waitFor(() => expect(shown.showError).toHaveBeenCalledTimes(1))
  expect(shown.setActive).toHaveBeenCalledWith(1, true)
  expect(shown.showError).toHaveBeenCalledWith('This product has no sizes. Add a size before you turn it on.')
})

test('turning on a product with no sizes tells the owner it needs a size, in Arabic', async () => {
  shown.setActive = vi.fn(async () => { throw needsSizeRefusal() })
  showAndPressTurnOn(arabic)

  await vi.waitFor(() => expect(shown.showError).toHaveBeenCalledTimes(1))
  expect(shown.showError).toHaveBeenCalledWith('هذا المنتج ليس له أي حجم. أضف حجماً قبل تفعيله.')
})

test('any other refusal still shows its own message, not the needs-a-size one', async () => {
  shown.setActive = vi.fn(async () => {
    throw new DesktopInvokeError({ kind: 'backend', error: { code: 'not_found', message: 'Product was not found.' } })
  })
  showAndPressTurnOn(english)

  await vi.waitFor(() => expect(shown.showError).toHaveBeenCalledTimes(1))
  expect(shown.showError).toHaveBeenCalledWith(en.errors.not_found)
  expect(shown.showError).not.toHaveBeenCalledWith(en.products.needsSizeToTurnOn)
})

function openEdit(language: LanguageContextValue): string {
  let html = ''
  const draw = () => {
    live.begin()
    html = renderToStaticMarkup(
      <LanguageContext.Provider value={language}>
        <ProductsPage />
      </LanguageContext.Provider>,
    )
  }
  live.onChange(draw)
  draw()
  const button = findElement(shown.list, (element) => element.type === 'button' && element.props?.children === language.t.common.edit)
  ;(button!.props!.onClick as () => void)()
  return html
}

test('the product form calls a size a size and says what to type for a plain product', () => {
  const inEnglish = openEdit(english)
  expect(inEnglish).toContain('>Sizes</span>')
  expect(inEnglish).toContain('Add size')
  expect(inEnglish).toContain('For a plain product, type how it is sold, such as &quot;kilo&quot; or &quot;piece&quot;.')

  live.reset()
  const inArabic = openEdit(arabic)
  expect(inArabic).toContain('الأحجام')
  expect(inArabic).toContain('إضافة حجم')
  expect(inArabic).toContain('للمنتج العادي اكتب طريقة بيعه، مثل «كيلو» أو «حبة».')
  expect(inArabic).not.toContain('صنف')
})
