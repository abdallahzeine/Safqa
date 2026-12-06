import type { Product } from '../api/contracts.ts'

export type CategoryChip =
  | { key: 'all'; count: number }
  | { key: `cat:${string}`; name: string; count: number }

export function categoryChips(products: readonly Pick<Product, 'category'>[]): CategoryChip[] {
  const counts = new Map<string, number>()
  for (const product of products) {
    const name = product.category.trim()
    if (name) counts.set(name, (counts.get(name) ?? 0) + 1)
  }

  const chips: CategoryChip[] = [{ key: 'all', count: products.length }]
  for (const [name, count] of [...counts].sort(([a], [b]) => a.localeCompare(b))) {
    chips.push({ key: `cat:${name}`, name, count })
  }
  return chips
}
