import { renderToStaticMarkup } from 'react-dom/server'
import { beforeEach, expect, test, vi } from 'vitest'
import { clearSession, setSession } from '../api/client'
import { commandSchemas, type Doc } from '../api/contracts'
import { fake } from '../test/fakeInvoke'
import { DocumentPreview, DocView } from './DocView'

vi.mock('@tauri-apps/api/core', () => import('../test/fakeInvoke'))

// The preview loads through `useLoad`, whose effect does not run here. This keeps the loader the
// preview gives it, so the test can run it once and see what it asks Rust.
const loader = vi.hoisted(() => ({ load: null as (() => Promise<unknown>) | null }))
vi.mock('../hooks', () => ({
  useLoad: (load: () => Promise<unknown>) => {
    loader.load = load
    return { data: null, loading: false, error: null, reload: async () => {} }
  },
}))

const sessionId = '7d1c9e52-3b4a-4f60-8a1d-5e2f9c0b7a34'

// The lines exactly as Rust sends them: the kind of a line is its `type`.
const doc: Doc = {
  lines: [
    { type: 'text', text: 'Test Shop', align: 'center', size: 'large', bold: true },
    { type: 'text', text: 'Thank you', align: 'start', size: 'normal', bold: false },
    { type: 'row', label: 'Total', value: '4,000.00', bold: true },
    { type: 'row', label: 'Paid', value: '1,000.00', bold: false },
    { type: 'rule' },
    { type: 'gap' },
  ],
}

beforeEach(() => {
  fake.reset()
  clearSession()
})

test('the document is drawn line by line from the lines Rust sends', () => {
  const html = renderToStaticMarkup(<DocView doc={doc} />)

  expect(html).toMatch(/<p class="text-center [^"]*text-lg font-bold"><bdi>Test Shop<\/bdi><\/p>/)
  expect(html).toMatch(/<p class="text-start [^"]*"><bdi>Thank you<\/bdi><\/p>/)
  expect(html).toMatch(/<div class="flex justify-between gap-3 font-bold">.*<bdi>Total<\/bdi>.*<bdi>4,000\.00<\/bdi>/)
  expect(html).toMatch(/<div class="flex justify-between gap-3 ">.*<bdi>Paid<\/bdi>.*<bdi>1,000\.00<\/bdi>/)
  expect(html.match(/<hr /g)).toHaveLength(1)
  expect(html.match(/<div class="h-3" aria-hidden="true">/g)).toHaveLength(1)
})

test('a preview is one call to Rust that returns the paper and the document it was drawn from', async () => {
  setSession(sessionId)
  const input = commandSchemas.document_image.input.parse({ kind: 'closeout', id: 7 })
  fake.reply('document_image', { width: 576, height: 200, bits: 'gIAAAA==', doc })

  renderToStaticMarkup(<DocumentPreview input={input} />)
  const shown = await loader.load?.()

  expect(shown).toEqual({ input, image: { width: 576, height: 200, bits: 'gIAAAA==' }, doc })
  expect(fake.calls('document_image')).toEqual([{ request: { session_id: sessionId, input } }])
  expect(fake.calls('document_get')).toEqual([])
})
