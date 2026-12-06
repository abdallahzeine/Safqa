const ARABIC_MARKS = /[\u0610-\u061a\u064b-\u065f\u0670\u06d6-\u06dc\u06df-\u06e4\u06e7-\u06e8\u06ea-\u06edـ]/gu

export function foldName(name: string): string {
  return name.toLowerCase()
    .replace(ARABIC_MARKS, '')
    .replace(/[أإآ]/gu, 'ا')
    .replace(/ة/gu, 'ه')
    .replace(/ى/gu, 'ي')
    .trim()
    .replace(/\s+/gu, ' ')
}

export function similarCustomers(input: string, names: readonly string[]): string[] {
  const folded = foldName(input)
  return names.filter(name => name !== input && foldName(name) === folded)
}
